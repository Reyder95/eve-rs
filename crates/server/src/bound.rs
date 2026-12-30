//! Bound objects: parts of a service that the client holds on to, such as one hangar.
//!
//! The client binds an object on a service and gets an ID for it. After that its calls go to the
//! ID, without the name of the service.

use std::collections::HashMap;

use wire::PyValue;

use crate::clock;
use crate::handshake::NODE_ID;
use crate::services::values::text;

/// The objects one client has.
pub struct BoundObjects {
    last_number: i64,
    /// The service of each object, by the object's ID.
    services: HashMap<String, String>,
    /// The ones made since the last reply, with the time they were made. The reply lists them.
    new: Vec<(String, i64)>,
}

impl BoundObjects {
    pub fn new() -> Self {
        BoundObjects {
            last_number: 0,
            services: HashMap::new(),
            new: Vec::new(),
        }
    }

    /// Makes a new object on the service, the way the client reads it.
    pub fn add(&mut self, service: &str) -> PyValue {
        self.last_number += 1;

        let id = format!("N={NODE_ID}:{}", self.last_number);
        let time = clock::now();

        let object = PyValue::PyTuple(vec![text(&id), PyValue::PyInteger(time)]);

        self.services.insert(id.clone(), service.to_string());
        self.new.push((id, time));

        PyValue::PySubStruct(Box::new(PyValue::PySubStream(Box::new(object))))
    }

    pub fn service_of(&self, id: &str) -> Option<&String> {
        self.services.get(id)
    }

    pub fn remove(&mut self, id: &str) {
        self.services.remove(id);
    }

    /// The objects the next reply has to list.
    pub fn take_new(&mut self) -> Vec<(String, i64)> {
        std::mem::take(&mut self.new)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_object_has_its_own_id() {
        let mut objects = BoundObjects::new();
        objects.add("invbroker");
        objects.add("dogmaIM");

        assert_eq!(objects.service_of("N=65450:1").unwrap(), "invbroker");
        assert_eq!(objects.service_of("N=65450:2").unwrap(), "dogmaIM");
        assert_eq!(objects.service_of("N=65450:3"), None);
    }

    #[test]
    fn an_object_is_shaped_like_the_recording() {
        let mut objects = BoundObjects::new();
        let object = objects.add("invbroker");
        let new = objects.take_new();

        let expected = format!("SubStruct(SubStream((b\"N=65450:1\", {})))", new[0].1);

        assert_eq!(object.to_string(), expected);
        assert_eq!(new[0].0, "N=65450:1");
        assert_eq!(objects.take_new(), vec![]);
    }

    #[test]
    fn a_removed_object_is_gone_and_its_id_is_not_used_again() {
        let mut objects = BoundObjects::new();
        objects.add("invbroker");
        objects.remove("N=65450:1");
        objects.add("dogmaIM");

        assert_eq!(objects.service_of("N=65450:1"), None);
        assert_eq!(objects.service_of("N=65450:2").unwrap(), "dogmaIM");
    }
}
