//! machoNet packets, which is everything the client sends once it's logged in.
//!
//! A packet is an object named for its kind, such as CallReq, holding 14 fields: the kind as a
//! number, where it's from, where it's going, the user, the payload, a dict of named values,
//! then eight fields the client uses to trace calls. A reply goes back the way the packet came,
//! with the trace fields copied over.

use wire::PyValue;

use crate::bound::{BoundObjects, Target};
use crate::clock;
use crate::handshake::{NODE_ID, machonet_address};
use crate::text;

pub const CALL_REQUEST: i64 = 6;
pub const CALL_RESPONSE: i64 = 7;
pub const NOTIFICATION: i64 = 12;
pub const ERROR_RESPONSE: i64 = 15;
pub const PING_REQUEST: i64 = 20;
pub const PING_RESPONSE: i64 = 21;

/// The kind of error where the packet holds the exception itself.
const WRAPPED_EXCEPTION: i64 = 2;

const FIELDS: usize = 14;

const PACKET_MODULE: &str = "carbon.common.script.net.machoNetPacket";

/// A node is one server. A call to "any" lets the server pick which node answers.
const NODE_ADDRESS: i64 = 1;
const BROADCAST_ADDRESS: i64 = 4;
const ANY_ADDRESS: i64 = 8;

/// How much of a strange packet goes into an error.
const SHOWN_CHARACTERS: usize = 200;

/// What each server along the way adds to a ping. A proxy passes it to a server and back again,
/// and this server is both, so it adds all six. The names are the ones in the recording.
const PING_STAGES: [&str; 6] = [
    "proxy::handle_message",
    "proxy::writing",
    "server::handle_message",
    "server::turnaround",
    "proxy::handle_message",
    "proxy::writing",
];

#[derive(Debug, Clone, PartialEq)]
pub struct Packet {
    pub kind: i64,
    /// Such as "carbon.common.script.net.machoNetPacket.CallReq".
    pub name: String,
    pub source: PyValue,
    pub destination: PyValue,
    pub user_id: PyValue,
    pub payload: PyValue,
    /// The named values, then the trace fields.
    pub rest: Vec<PyValue>,
}

impl Packet {
    /// The end of the name, such as "CallReq".
    pub fn short_name(&self) -> &str {
        match self.name.rsplit_once('.') {
            Some((_, short_name)) => short_name,
            None => &self.name,
        }
    }
}

/// What a CallReq asks for.
#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    pub service: String,
    pub method: String,
    pub args: PyValue,
    pub kwargs: PyValue,
    /// When a bound inventory is called, the ID of the place its items are in.
    pub inventory: Option<i64>,
}

pub fn read(message: &PyValue) -> Result<Packet, String> {
    let (name, args) = match message {
        PyValue::PyObject { name, args } => (name, args),
        _ => return Err(not_a_packet(message)),
    };

    let fields = match args.as_ref() {
        PyValue::PyTuple(fields) => fields,
        _ => return Err(not_a_packet(message)),
    };

    if fields.len() != FIELDS {
        return Err(not_a_packet(message));
    }

    let kind = match &fields[0] {
        PyValue::PyInteger(kind) => *kind,
        _ => return Err(not_a_packet(message)),
    };

    Ok(Packet {
        kind,
        name: name.clone(),
        source: fields[1].clone(),
        destination: fields[2].clone(),
        user_id: fields[3].clone(),
        payload: fields[4].clone(),
        rest: fields[5..].to_vec(),
    })
}

/// The service comes from where the packet is going, or from the bound object that's called. The
/// payload holds one tuple: a number, then a substream with the call itself, which is (who's
/// called, method, args, kwargs).
pub fn read_call(packet: &Packet, objects: &BoundObjects) -> Result<Call, String> {
    let body = match call_body(&packet.payload) {
        Some(body) => body,
        None => {
            let reason = format!(
                "the call has an invalid format: {}",
                text::shorten(&packet.payload.to_string(), SHOWN_CHARACTERS)
            );

            return Err(reason);
        }
    };

    let target = match (service_name(&packet.destination), &body[0]) {
        (Some(service), _) => Target {
            service,
            inventory: None,
        },
        (None, PyValue::PyString(id)) => {
            let id = String::from_utf8_lossy(id);

            match objects.target(&id) {
                Some(target) => target.clone(),
                None => return Err(format!("the call is to {id}, which isn't bound")),
            }
        }
        (None, _) => {
            let reason = format!(
                "the call isn't addressed to a service: {}",
                text::shorten(&packet.destination.to_string(), SHOWN_CHARACTERS)
            );

            return Err(reason);
        }
    };

    let method = match &body[1] {
        PyValue::PyString(method) => String::from_utf8_lossy(method).to_string(),
        other => {
            let service = &target.service;
            return Err(format!("invalid method in the call to {service}: {other}"));
        }
    };

    Ok(Call {
        service: target.service,
        method,
        args: body[2].clone(),
        kwargs: body[3].clone(),
        inventory: target.inventory,
    })
}

/// The call that comes along with `MachoBindObject`, whose arguments are (what to bind, first
/// call). That one is (method, args, kwargs), or None.
pub fn first_call(bind: &Call) -> Option<Call> {
    let bind_args = match &bind.args {
        PyValue::PyTuple(args) => args,
        _ => return None,
    };

    let parts = match bind_args.get(1) {
        Some(PyValue::PyTuple(parts)) => parts,
        _ => return None,
    };

    if parts.len() != 3 {
        return None;
    }

    let method = match &parts[0] {
        PyValue::PyString(method) => String::from_utf8_lossy(method).to_string(),
        _ => return None,
    };

    Some(Call {
        service: bind.service.clone(),
        method,
        args: parts[1].clone(),
        kwargs: parts[2].clone(),
        inventory: None,
    })
}

/// The IDs of the bound objects the client is done with. They're in the named values, as a dict
/// from each ID to its time.
pub fn released_objects(packet: &Packet) -> Vec<String> {
    let mut ids = Vec::new();

    let named = match packet.rest.first() {
        Some(PyValue::PyDict(named)) => named,
        _ => return ids,
    };

    for (name, value) in named {
        if *name != PyValue::PyString(b"OID-".to_vec()) {
            continue;
        }

        let released = match value {
            PyValue::PyDict(released) => released,
            _ => continue,
        };

        for (id, _) in released {
            if let PyValue::PyString(id) = id {
                ids.push(String::from_utf8_lossy(id).to_string());
            }
        }
    }

    ids
}

/// `new_objects` are the bound objects in the result, each with its ID and time. The client only
/// keeps the ones that are listed in the named values too.
pub fn call_response(packet: &Packet, result: PyValue, new_objects: &[(String, i64)]) -> PyValue {
    let payload = PyValue::PyTuple(vec![PyValue::PySubStream(Box::new(result))]);
    let mut named = Vec::new();

    if !new_objects.is_empty() {
        let mut times = Vec::new();

        for (id, time) in new_objects {
            let id = PyValue::PyString(id.as_bytes().to_vec());
            times.push((id, PyValue::PyInteger(*time)));
        }

        named.push((PyValue::PyString(b"OID+".to_vec()), PyValue::PyDict(times)));
    }

    reply(packet, CALL_RESPONSE, "CallRsp", payload, named)
}

/// The client raises the exception where it made the call.
pub fn error_response(packet: &Packet, exception: PyValue) -> PyValue {
    let exception = PyValue::PySubStream(Box::new(exception));

    let payload = PyValue::PyTuple(vec![
        PyValue::PyInteger(packet.kind),
        PyValue::PyInteger(WRAPPED_EXCEPTION),
        PyValue::PyTuple(vec![exception]),
    ]);

    reply(packet, ERROR_RESPONSE, "ErrorResponse", payload, Vec::new())
}

/// The client sends a list of stages, each one (started, finished, name) on EVE's clock. The
/// reply has the client's stages, then the server's.
pub fn ping_response(packet: &Packet) -> PyValue {
    let mut stages = ping_stages(&packet.payload);
    let now = clock::now();

    for name in PING_STAGES {
        stages.push(PyValue::PyTuple(vec![
            PyValue::PyInteger(now),
            PyValue::PyInteger(now),
            PyValue::PyString(name.as_bytes().to_vec()),
        ]));
    }

    let payload = PyValue::PyTuple(vec![PyValue::PyList(stages)]);
    reply(packet, PING_RESPONSE, "PingRsp", payload, Vec::new())
}

/// Tells the client that something happened, such as `OnItemsChanged`. It isn't a reply, so it has
/// no trace fields. `number` counts the notifications sent to this client, from 0.
pub fn notification(name: &str, args: PyValue, user_id: i64, number: i64) -> PyValue {
    // Addressed by the event's name. The recordings don't say which character it's for either
    let destination = PyValue::PyObject {
        name: format!("{PACKET_MODULE}.MachoAddress"),
        args: Box::new(PyValue::PyTuple(vec![
            PyValue::PyInteger(BROADCAST_ADDRESS),
            PyValue::PyString(name.as_bytes().to_vec()),
            PyValue::PyList(vec![]),
            PyValue::PyString(b"charid".to_vec()),
        ])),
    };

    // The 0 and the 1 were the same in every recording
    let args = PyValue::PyTuple(vec![PyValue::PyInteger(1), args]);
    let body = PyValue::PyTuple(vec![PyValue::PyInteger(0), args]);
    let body = PyValue::PyBuffer(wire::encode(&body));

    let payload = PyValue::PyTuple(vec![PyValue::PyInteger(0), body]);
    let count = (
        PyValue::PyString(b"sn".to_vec()),
        PyValue::PyInteger(number),
    );

    let mut fields = vec![
        PyValue::PyInteger(NOTIFICATION),
        machonet_address(NODE_ADDRESS, NODE_ID),
        destination,
        PyValue::PyInteger(user_id),
        PyValue::PyTuple(vec![payload]),
        PyValue::PyDict(vec![count]),
    ];

    while fields.len() < FIELDS {
        fields.push(PyValue::PyNone);
    }

    PyValue::PyObject {
        name: format!("{PACKET_MODULE}.Notification"),
        args: Box::new(PyValue::PyTuple(fields)),
    }
}

/// Back the way the packet came, with its trace fields. The named values are the reply's own.
fn reply(
    packet: &Packet,
    kind: i64,
    short_name: &str,
    payload: PyValue,
    named: Vec<(PyValue, PyValue)>,
) -> PyValue {
    let mut fields = vec![
        PyValue::PyInteger(kind),
        packet.destination.clone(),
        packet.source.clone(),
        packet.user_id.clone(),
        payload,
        PyValue::PyDict(named),
    ];

    for field in &packet.rest[1..] {
        fields.push(field.clone());
    }

    PyValue::PyObject {
        name: format!("{PACKET_MODULE}.{short_name}"),
        args: Box::new(PyValue::PyTuple(fields)),
    }
}

/// A node's address is (kind, node, service, call), and "any" leaves out the node.
fn service_name(address: &PyValue) -> Option<String> {
    let args = match address {
        PyValue::PyObject { args, .. } => args,
        _ => return None,
    };

    let items = match args.as_ref() {
        PyValue::PyTuple(items) => items,
        _ => return None,
    };

    let name = match items.first() {
        Some(PyValue::PyInteger(NODE_ADDRESS)) => items.get(2),
        Some(PyValue::PyInteger(ANY_ADDRESS)) => items.get(1),
        _ => None,
    };

    match name {
        Some(PyValue::PyString(name)) => Some(String::from_utf8_lossy(name).to_string()),
        _ => None,
    }
}

fn call_body(payload: &PyValue) -> Option<&[PyValue]> {
    let outer = match payload {
        PyValue::PyTuple(items) => items,
        _ => return None,
    };

    if outer.len() != 1 {
        return None;
    }

    let inner = match &outer[0] {
        PyValue::PyTuple(items) => items,
        _ => return None,
    };

    if inner.len() != 2 {
        return None;
    }

    let stream = match &inner[1] {
        PyValue::PySubStream(stream) => stream,
        _ => return None,
    };

    let body = match stream.as_ref() {
        PyValue::PyTuple(body) => body,
        _ => return None,
    };

    if body.len() != 4 {
        return None;
    }

    Some(body)
}

/// A ping that isn't shaped right still gets an answer, with the server's stages only.
fn ping_stages(payload: &PyValue) -> Vec<PyValue> {
    let items = match payload {
        PyValue::PyTuple(items) => items,
        _ => return Vec::new(),
    };

    match items.first() {
        Some(PyValue::PyList(stages)) => stages.clone(),
        _ => Vec::new(),
    }
}

fn not_a_packet(message: &PyValue) -> String {
    let shown = text::shorten(&message.to_string(), SHOWN_CHARACTERS);
    format!("expected a machoNet packet, got {shown}")
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use wire::PyValue::*;

    // Shaped like the recording's packets from the client

    fn address(items: Vec<PyValue>) -> PyValue {
        PyObject {
            name: "carbon.common.script.net.machoNetAddress.MachoAddress".to_string(),
            args: Box::new(PyTuple(items)),
        }
    }

    fn client(call_id: i64) -> PyValue {
        address(vec![PyInteger(2), PyInteger(0), PyInteger(call_id), PyNone])
    }

    fn trace_id() -> PyValue {
        PyString(b"8f470cb7-e7e4-45fd-916a-71abc472827d".to_vec())
    }

    pub fn packet(
        name: &str,
        kind: i64,
        destination: PyValue,
        payload: PyValue,
        named: PyValue,
    ) -> PyValue {
        let mut fields = vec![
            PyInteger(kind),
            client(1),
            destination,
            PyInteger(505),
            payload,
            named,
            PyNone,
            trace_id(),
        ];

        for _ in 0..6 {
            fields.push(PyNone);
        }

        PyObject {
            name: format!("carbon.common.script.net.machoNetPacket.{name}"),
            args: Box::new(PyTuple(fields)),
        }
    }

    fn call_payload(kind: i64, called: PyValue, method: &str, args: Vec<PyValue>) -> PyValue {
        let body = PyTuple(vec![
            called,
            PyString(method.as_bytes().to_vec()),
            PyTuple(args),
            PyDict(vec![(PyString(b"machoVersion".to_vec()), PyInteger(1))]),
        ]);

        PyTuple(vec![PyTuple(vec![
            PyInteger(kind),
            PySubStream(Box::new(body)),
        ])])
    }

    pub fn call_to_service(service: &str, method: &str, args: Vec<PyValue>) -> PyValue {
        let service = PyString(service.as_bytes().to_vec());
        let destination = address(vec![PyInteger(8), service, PyNone]);
        let payload = call_payload(0, PyInteger(1), method, args);

        packet("CallReq", 6, destination, payload, PyNone)
    }

    // The recording's #94 is one of these
    pub fn call_to_object(id: &str, method: &str, args: Vec<PyValue>) -> PyValue {
        let destination = address(vec![PyInteger(1), PyInteger(65450), PyNone, PyNone]);
        let payload = call_payload(1, PyString(id.as_bytes().to_vec()), method, args);

        packet("CallReq", 6, destination, payload, PyNone)
    }

    // The recording's #15
    fn get_service_info() -> PyValue {
        let machonet = address(vec![
            PyInteger(1),
            PyInteger(65450),
            PyString(b"machoNet".to_vec()),
            PyNone,
        ]);

        let payload = call_payload(0, PyInteger(1), "GetServiceInfo", vec![]);
        packet("CallReq", 6, machonet, payload, PyNone)
    }

    // The recording's #17
    fn get_blacklisted_planets() -> PyValue {
        call_to_service("config", "GetBlackListedPlanets", vec![])
    }

    // The recording's #22
    fn ping() -> PyValue {
        let anywhere = address(vec![PyInteger(8), PyNone, PyNone]);

        let stages = PyList(vec![PyTuple(vec![
            PyInteger(134425666292260470),
            PyInteger(134425666295709755),
            PyUnicodeString("client::start".to_string()),
        ])]);

        packet("PingReq", 20, anywhere, PyTuple(vec![stages]), PyNone)
    }

    pub fn fields(reply: &PyValue) -> Vec<PyValue> {
        match reply {
            PyObject { args, .. } => match args.as_ref() {
                PyTuple(fields) => fields.clone(),
                other => panic!("expected a tuple, got {other}"),
            },
            other => panic!("expected an object, got {other}"),
        }
    }

    #[test]
    fn a_call_to_a_node_names_its_service_and_method() {
        let packet = read(&get_service_info()).unwrap();

        assert_eq!(packet.kind, CALL_REQUEST);
        assert_eq!(packet.short_name(), "CallReq");

        let call = read_call(&packet, &BoundObjects::new()).unwrap();
        assert_eq!(call.service, "machoNet");
        assert_eq!(call.method, "GetServiceInfo");
        assert_eq!(call.args, PyTuple(vec![]));
    }

    #[test]
    fn a_call_to_any_node_names_its_service_too() {
        let packet = read(&get_blacklisted_planets()).unwrap();
        let call = read_call(&packet, &BoundObjects::new()).unwrap();

        assert_eq!(call.service, "config");
        assert_eq!(call.method, "GetBlackListedPlanets");
    }

    #[test]
    fn something_else_is_not_a_packet() {
        assert_eq!(
            read(&PyInteger(5)),
            Err("expected a machoNet packet, got 5".to_string())
        );
    }

    #[test]
    fn a_call_without_a_service_says_so() {
        let anywhere = address(vec![PyInteger(8), PyNone, PyNone]);
        let payload = call_payload(0, PyInteger(1), "GetTime", vec![]);
        let call = read(&packet("CallReq", 6, anywhere, payload, PyNone)).unwrap();

        assert_eq!(
            read_call(&call, &BoundObjects::new()),
            Err("the call isn't addressed to a service: \
                 carbon.common.script.net.machoNetAddress.MachoAddress((8, None, None))"
                .to_string())
        );
    }

    #[test]
    fn a_call_to_an_unknown_object_says_so() {
        let call = read(&call_to_object("N=65450:9", "List", vec![])).unwrap();

        assert_eq!(
            read_call(&call, &BoundObjects::new()),
            Err("the call is to N=65450:9, which isn't bound".to_string())
        );
    }

    #[test]
    fn the_response_goes_back_like_the_recording() {
        let packet = read(&get_service_info()).unwrap();
        let reply = call_response(&packet, PyInteger(1), &[]);

        let machonet = address(vec![
            PyInteger(1),
            PyInteger(65450),
            PyString(b"machoNet".to_vec()),
            PyNone,
        ]);

        let mut recorded = vec![
            PyInteger(7),
            machonet,
            client(1),
            PyInteger(505),
            PyTuple(vec![PySubStream(Box::new(PyInteger(1)))]),
            PyDict(vec![]),
            PyNone,
            trace_id(),
        ];

        for _ in 0..6 {
            recorded.push(PyNone);
        }

        assert_eq!(fields(&reply), recorded);

        match &reply {
            PyObject { name, .. } => {
                assert_eq!(name, "carbon.common.script.net.machoNetPacket.CallRsp")
            }
            other => panic!("expected an object, got {other}"),
        }
    }

    #[test]
    fn an_error_holds_the_kind_of_packet_it_answers() {
        let packet = read(&get_service_info()).unwrap();
        let reply = fields(&error_response(&packet, PyInteger(1)));

        let payload = PyTuple(vec![
            PyInteger(6),
            PyInteger(2),
            PyTuple(vec![PySubStream(Box::new(PyInteger(1)))]),
        ]);

        assert_eq!(reply[0], PyInteger(15));
        assert_eq!(reply[2], client(1));
        assert_eq!(reply[4], payload);
    }

    #[test]
    fn a_ping_comes_back_with_the_servers_stages() {
        let packet = read(&ping()).unwrap();
        let reply = fields(&ping_response(&packet));

        assert_eq!(reply[0], PyInteger(21));
        assert_eq!(reply[2], client(1));

        let stages = match &reply[4] {
            PyTuple(items) => match &items[0] {
                PyList(stages) => stages.clone(),
                other => panic!("expected a list, got {other}"),
            },
            other => panic!("expected a tuple, got {other}"),
        };

        assert_eq!(stages.len(), 7);
        assert_eq!(stages[0], ping_stages(&packet.payload)[0]);

        match &stages[4] {
            PyTuple(stage) => {
                assert_eq!(stage[2], PyString(b"server::turnaround".to_vec()))
            }
            other => panic!("expected a tuple, got {other}"),
        }
    }

    #[test]
    fn a_notification_is_shaped_like_the_recording() {
        let args = PyTuple(vec![PyList(vec![]), PyDict(vec![]), PyNone]);
        let notification = notification("OnItemsChanged", args.clone(), 505, 18);

        // The recording's #296
        let start = "carbon.common.script.net.machoNetPacket.Notification((12, \
            carbon.common.script.net.machoNetPacket.MachoAddress((1, 65450, None, None)), \
            carbon.common.script.net.machoNetPacket.MachoAddress((4, b\"OnItemsChanged\", [], \
            b\"charid\")), 505, ((0, buffer(";

        let end = ")),), {b\"sn\": 18}, None, None, None, None, None, None, None, None))";
        let shown = notification.to_string();

        assert!(shown.starts_with(start), "{shown}");
        assert!(shown.ends_with(end), "{shown}");

        let body = match &fields(&notification)[4] {
            PyTuple(payload) => match &payload[0] {
                PyTuple(parts) => match &parts[1] {
                    PyBuffer(body) => wire::decode(body).unwrap(),
                    other => panic!("expected a buffer, got {other}"),
                },
                other => panic!("expected a tuple, got {other}"),
            },
            other => panic!("expected a tuple, got {other}"),
        };

        let expected = PyTuple(vec![PyInteger(0), PyTuple(vec![PyInteger(1), args])]);
        assert_eq!(body, expected);
    }

    #[test]
    fn the_replies_can_be_encoded() {
        let call = read(&get_service_info()).unwrap();
        let ping = read(&ping()).unwrap();

        let new_objects = [("N=65450:1".to_string(), 5)];

        let replies = vec![
            call_response(&call, PyNone, &new_objects),
            ping_response(&ping),
        ];

        for reply in &replies {
            assert_eq!(&wire::decode(&wire::encode(reply)).unwrap(), reply);
        }
    }
}
