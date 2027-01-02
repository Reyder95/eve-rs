//! The client's crash reporting.

use wire::PyValue;

use crate::packet::Call;
use crate::services::Answer;
use crate::services::values::text_at;
use crate::text::shorten;

/// The most characters of a report that go in the log. A usual one has about 2,000.
const LONGEST_REPORT: usize = 20_000;

pub fn call(call: &Call) -> Answer {
    match call.method.as_str() {
        "BeanCount" => Answer::Result(bean_count()),
        "SendClientStackTraceAlert" => client_error(call),
        _ => Answer::Unhandled,
    }
}

/// The arguments are the error's hash with a short trace, then the full report.
fn client_error(call: &Call) -> Answer {
    match text_at(&call.args, 1) {
        Some(report) => Answer::ClientError(readable(&report)),
        None => Answer::Unhandled,
    }
}

/// The report on lines of its own, indented under the log line. Everything from "Thread Locals"
/// on is the client's session, which is left out.
fn readable(report: &str) -> String {
    let report = match report.split_once("Thread Locals") {
        Some((error, _session)) => error,
        None => report,
    };

    let mut out = String::new();

    for line in shorten(report, LONGEST_REPORT).lines() {
        let line = line.replace("<pre>", "");
        let line = line.trim_end();

        if line.is_empty() {
            continue;
        }

        out.push_str("\n    ");
        out.push_str(line);
    }

    out
}

/// The client asks about an error by its hash before sending the details, and reads two values
/// back: an error ID and how much to send. None for both means "not seen before".
fn bean_count() -> PyValue {
    PyValue::PyTuple(vec![PyValue::PyNone, PyValue::PyNone])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::call_to;
    use crate::services::values::text;

    #[test]
    fn a_client_error_is_shown_without_the_session() {
        let report = "EXCEPTION #6\n \nThrown at:\n <pre>/boat.py(55) Row\n        oars = None\n  \n\
                      Thread Locals:  session was <Session: (charid:90000001)>\nEXCEPTION END\n";

        let short = PyValue::PyTuple(vec![PyValue::PyInteger(5), text("Thrown at: Row")]);

        let mut call = call_to("alert", "SendClientStackTraceAlert");
        call.args = PyValue::PyTuple(vec![short, text(report), text("Error"), PyValue::PyNone]);

        let expected =
            "\n    EXCEPTION #6\n    Thrown at:\n     /boat.py(55) Row\n            oars = None";

        assert_eq!(
            super::call(&call),
            Answer::ClientError(expected.to_string())
        );
    }

    #[test]
    fn a_report_without_text_is_unhandled() {
        let call = call_to("alert", "SendClientStackTraceAlert");

        assert_eq!(super::call(&call), Answer::Unhandled);
    }

    #[test]
    fn every_error_is_new() {
        let call = call_to("alert", "BeanCount");

        let expected = PyValue::PyTuple(vec![PyValue::PyNone, PyValue::PyNone]);

        assert_eq!(super::call(&call), Answer::Result(expected));
    }
}
