//! The signed function: the Python that the client runs while it logs in.

/// A Python expression with two parts.
///
/// The first turns off the client's automatic login. The login screen repeats that login until the
/// client has its account ID, which arrives shortly after the login finishes. A repeat in between
/// replaces the connection that just logged in, and the client shows "Connection Lost".
///
/// The second changes the question the client asks before it repackages something with items
/// inside. The client's own text only mentions upgrades. `setattr` returns None, so the `or`s run
/// all of them and end with the message.
pub const SIGNED_FUNCTION: &str = "(\
    setattr(sm.GetService('connection'), 'TryAutomaticLogin', lambda: None), \
    setattr(cfg, 'GetMessage', (lambda original: lambda key, *args, **named: \
        (lambda message: message if key != 'ConfirmRepackageSomethingWithUpgrades' else (\
            setattr(message, 'title', 'Repackage') \
            or setattr(message, 'text', \
                'There are items inside, continuing will make them lost forever.') \
            or setattr(message, 'suppress', False) \
            or message\
        ))(original(key, *args, **named))\
    )(cfg.GetMessage)), \
    None)[-1]";
