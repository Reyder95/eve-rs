//! What the page is given to show on the Characters tab. The keys stay out of it.

use serde::Serialize;

use crate::characters::server_sets::{Character, Group, ServerSet, ServerSets};
use crate::characters::{InUse, LOCAL, external_id};
use crate::game::Clients;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetView {
    /// What the page calls the set in its requests.
    pub id: String,
    pub name: String,
    /// Whether it's the server the launcher is set to.
    pub in_use: bool,
    /// Only known for the server in use.
    pub online: bool,
    pub external: bool,
    pub check_passwords: bool,
    pub auto_create_accounts: bool,
    /// Set when the server answers at an address its keys haven't been sent to.
    pub new_address: Option<String>,
    /// Why the server can't be used even though something answers.
    pub problem: Option<String>,
    pub accounts: Vec<AccountView>,
    pub groups: Vec<Group>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountView {
    pub name: String,
    /// Whether the launcher has a key for it.
    pub signed_in: bool,
    /// Whether a client was started for it and hasn't logged in yet.
    pub starting: bool,
    /// Whether a client is logged in to it.
    pub logged_in: bool,
    /// The ID of the character being played.
    pub in_game: Option<i64>,
    pub characters: Vec<Character>,
}

/// Local first, then the external servers. The server in use is always in the list, even with
/// nothing saved for it.
pub fn all(sets: &ServerSets, in_use: &InUse) -> Vec<SetView> {
    let mut views = Vec::new();

    let mut local = view(LOCAL.to_string(), "Local".to_string());

    if let Some(set) = sets.find(&sets.last_local, false) {
        local.accounts = accounts(set);
        local.groups = set.groups.clone();
    }

    if !in_use.external {
        show_server(&mut local, in_use);
    }

    views.push(local);

    let id_in_use = external_in_use(sets, in_use);
    let mut found = false;

    for set in &sets.sets {
        let address = match set.address {
            Some(address) => address,
            None => continue,
        };

        let mut external = view(external_id(&set.id), address.to_string());
        external.external = true;
        external.accounts = accounts(set);
        external.groups = set.groups.clone();

        if id_in_use.as_ref() == Some(&set.id) {
            found = true;
            show_server(&mut external, in_use);

            if in_use.address != Some(address) {
                external.new_address = in_use.address.map(|address| address.to_string());
            }
        }

        views.push(external);
    }

    if in_use.external && !found {
        let name = match in_use.address {
            Some(address) => address.to_string(),
            None => "External Server".to_string(),
        };

        let id = id_in_use.unwrap_or_default();
        let mut external = view(external_id(&id), name);
        external.external = true;

        show_server(&mut external, in_use);
        views.push(external);
    }

    views
}

/// The ID of the external server in use. While it doesn't answer, it's taken to be the server
/// last used at that address.
fn external_in_use(sets: &ServerSets, in_use: &InUse) -> Option<String> {
    if !in_use.external {
        return None;
    }

    if let Some(server) = &in_use.server {
        return Some(server.id.clone());
    }

    let set = sets.at_address(in_use.address?)?;
    Some(set.id.clone())
}

fn view(id: String, name: String) -> SetView {
    SetView {
        id,
        name,
        in_use: false,
        online: false,
        external: false,
        check_passwords: false,
        auto_create_accounts: false,
        new_address: None,
        problem: None,
        accounts: Vec::new(),
        groups: Vec::new(),
    }
}

fn show_server(view: &mut SetView, in_use: &InUse) {
    view.in_use = true;
    view.problem = in_use.problem.clone();

    if let Some(server) = &in_use.server {
        view.online = true;
        view.check_passwords = server.check_passwords;
        view.auto_create_accounts = server.auto_create_accounts;
    }
}

fn accounts(set: &ServerSet) -> Vec<AccountView> {
    let mut views = Vec::new();

    for account in &set.accounts {
        views.push(AccountView {
            name: account.name.clone(),
            signed_in: !account.key.is_empty(),
            starting: false,
            logged_in: account.logged_in,
            in_game: account.in_game,
            characters: account.characters.clone(),
        });
    }

    views
}

/// Marks the accounts whose client is still on its way to logging in.
pub fn show_starting(sets: &mut [SetView], clients: &Clients) {
    for set in sets {
        for account in &mut set.accounts {
            account.starting = !account.logged_in && clients.starting(&set.id, &account.name);
        }
    }
}
