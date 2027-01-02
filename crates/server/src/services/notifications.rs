//! Notifications, such as a finished contract or a declared war.

use wire::DbType;

use crate::packet::Call;
use crate::services::Answer;
use crate::services::values::empty_table;

const NOTIFICATION_COLUMNS: &[(&str, DbType)] = &[
    ("notificationID", DbType::I8),
    ("typeID", DbType::I4),
    ("senderID", DbType::I8),
    ("receiverID", DbType::I8),
    ("processed", DbType::Bool),
    ("created", DbType::FileTime),
    ("data", DbType::WStr),
    ("deleted", DbType::Bool),
];

pub fn call(call: &Call) -> Answer {
    match call.method.as_str() {
        "GetAllNotifications" => Answer::Result(empty_table(NOTIFICATION_COLUMNS)),
        // The ones the player hasn't read
        "GetUnprocessed" => Answer::Result(empty_table(NOTIFICATION_COLUMNS)),
        // One kind of notification, such as the ones about contacts
        "GetByGroupID" => Answer::Result(empty_table(NOTIFICATION_COLUMNS)),
        _ => Answer::Unhandled,
    }
}

#[cfg(test)]
mod tests {
    use crate::services::tests::answer_in_game;

    #[test]
    fn there_are_no_notifications() {
        // The recording's #264
        let recorded = "ObjectEx2(((carbon.common.script.sys.crowset.CRowset,), \
                        {b\"header\": ObjectEx1((blue.DBRowDescriptor, \
                        (((b\"notificationID\", 20), (b\"typeID\", 3), (b\"senderID\", 20), \
                        (b\"receiverID\", 20), (b\"processed\", 11), (b\"created\", 64), \
                        (b\"data\", 130), (b\"deleted\", 11)),)))}))";

        assert_eq!(
            answer_in_game("notificationMgr", "GetAllNotifications"),
            recorded
        );

        assert_eq!(answer_in_game("notificationMgr", "GetByGroupID"), recorded);
        assert_eq!(
            answer_in_game("notificationMgr", "GetUnprocessed"),
            recorded
        );
    }
}
