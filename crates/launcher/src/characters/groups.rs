//! Changing a server set's groups. None of this needs the server.

use serde::Deserialize;

use crate::characters::server_sets::{Group, Member, ServerSet};

pub fn create(set: &mut ServerSet, name: &str) -> Result<(), String> {
    let name = checked_name(set, name, None)?;
    let mut last_id = 0;

    for group in &set.groups {
        last_id = last_id.max(group.id);
    }

    set.groups.push(Group {
        id: last_id + 1,
        name,
        members: Vec::new(),
    });

    Ok(())
}

pub fn rename(set: &mut ServerSet, id: u32, name: &str) -> Result<(), String> {
    let name = checked_name(set, name, Some(id))?;
    find(set, id)?.name = name;
    Ok(())
}

pub fn delete(set: &mut ServerSet, id: u32) {
    set.groups.retain(|group| group.id != id);
}

pub fn add(set: &mut ServerSet, id: u32, member: Member) -> Result<(), String> {
    if !set.has_character(&member.account, member.character) {
        return Err("couldn't find that character".to_string());
    }

    let group = find(set, id)?;

    for existing in &group.members {
        if existing.account == member.account {
            let account = &member.account;
            return Err(format!("the group already has a character from {account}"));
        }
    }

    group.members.push(member);
    Ok(())
}

/// The account is enough to find the character, since a group only has one from each.
pub fn remove(set: &mut ServerSet, id: u32, account: &str) -> Result<(), String> {
    let group = find(set, id)?;
    group.members.retain(|member| member.account != account);
    Ok(())
}

/// Where a dragged character is dropped.
#[derive(Deserialize)]
pub struct Move {
    pub account: String,
    pub from: u32,
    /// The same group as `from` when the character only changes places in it.
    pub to: u32,
    /// The account whose character it's dropped in front of. None is the end of the group.
    pub before: Option<String>,
    /// Keeps the character in the first group too.
    pub copy: bool,
}

pub fn move_member(set: &mut ServerSet, change: &Move) -> Result<(), String> {
    if change.from != change.to {
        let members = &find(set, change.from)?.members;

        let member = match position(members, &change.account) {
            Some(index) => members[index].clone(),
            None => return Err("couldn't find that character".to_string()),
        };

        // This is what can be refused, so it's done before anything else changes
        add(set, change.to, member)?;

        if !change.copy {
            remove(set, change.from, &change.account)?;
        }
    }

    let members = &mut find(set, change.to)?.members;
    place(members, &change.account, change.before.as_deref());
    Ok(())
}

fn place(members: &mut Vec<Member>, account: &str, before: Option<&str>) {
    // Dropped where it already is
    if before == Some(account) {
        return;
    }

    let member = match position(members, account) {
        Some(index) => members.remove(index),
        None => return,
    };

    let next = match before {
        Some(before) => position(members, before),
        None => None,
    };

    match next {
        Some(index) => members.insert(index, member),
        None => members.push(member),
    }
}

fn position(members: &[Member], account: &str) -> Option<usize> {
    members.iter().position(|member| member.account == account)
}

fn find(set: &mut ServerSet, id: u32) -> Result<&mut Group, String> {
    for group in &mut set.groups {
        if group.id == id {
            return Ok(group);
        }
    }

    Err("couldn't find that group".to_string())
}

/// The name without spaces around it. `own_id` is the group being renamed, which can keep its name.
fn checked_name(set: &ServerSet, name: &str, own_id: Option<u32>) -> Result<String, String> {
    let name = name.trim();

    if name.is_empty() {
        return Err("no name was entered".to_string());
    }

    for group in &set.groups {
        if Some(group.id) != own_id && group.name.to_lowercase() == name.to_lowercase() {
            return Err(format!("the group {} already exists", group.name));
        }
    }

    Ok(name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::characters::server_sets::{Account, Character};

    fn account(name: &str, character_ids: &[i64]) -> Account {
        let mut characters = Vec::new();

        for id in character_ids {
            characters.push(Character {
                id: *id,
                name: format!("Character {id}"),
                ship: None,
                station: None,
            });
        }

        Account {
            name: name.to_string(),
            key: "key".to_string(),
            characters,
            logged_in: false,
            in_game: None,
        }
    }

    /// Scarlet has the characters 1 and 2, and Crimson has 3.
    fn set() -> ServerSet {
        ServerSet {
            id: "home".to_string(),
            address: None,
            accounts: vec![account("Scarlet", &[1, 2]), account("Crimson", &[3])],
            groups: Vec::new(),
        }
    }

    fn member(account: &str, character: i64) -> Member {
        Member {
            account: account.to_string(),
            character,
        }
    }

    #[test]
    fn a_group_has_one_character_from_each_account() {
        let mut set = set();
        create(&mut set, " Miners ").unwrap();
        create(&mut set, "Fighters").unwrap();
        assert_eq!(set.groups[0].name, "Miners");

        add(&mut set, 1, member("Scarlet", 1)).unwrap();
        add(&mut set, 1, member("Crimson", 3)).unwrap();

        for id in [1, 2] {
            let error = add(&mut set, 1, member("Scarlet", id)).unwrap_err();
            assert_eq!(error, "the group already has a character from Scarlet");
        }

        // A character can be in more than one group
        add(&mut set, 2, member("Scarlet", 1)).unwrap();

        remove(&mut set, 1, "Scarlet").unwrap();
        assert_eq!(set.groups[0].members, [member("Crimson", 3)]);
        assert_eq!(set.groups[1].members, [member("Scarlet", 1)]);

        // Crimson doesn't have it, and there's no group 9
        assert!(add(&mut set, 2, member("Crimson", 1)).is_err());
        assert!(add(&mut set, 9, member("Crimson", 3)).is_err());
    }

    fn drop_at(account: &str, from: u32, to: u32, before: Option<&str>, copy: bool) -> Move {
        Move {
            account: account.to_string(),
            from,
            to,
            before: before.map(str::to_string),
            copy,
        }
    }

    #[test]
    fn a_character_changes_places_in_its_group() {
        let mut set = set();
        let scarlet = member("Scarlet", 1);
        let crimson = member("Crimson", 3);

        create(&mut set, "Miners").unwrap();
        add(&mut set, 1, scarlet.clone()).unwrap();
        add(&mut set, 1, crimson.clone()).unwrap();

        let to_the_front = drop_at("Crimson", 1, 1, Some("Scarlet"), false);
        move_member(&mut set, &to_the_front).unwrap();
        assert_eq!(set.groups[0].members, [crimson.clone(), scarlet.clone()]);

        let to_the_end = drop_at("Crimson", 1, 1, None, false);
        move_member(&mut set, &to_the_end).unwrap();
        assert_eq!(set.groups[0].members, [scarlet.clone(), crimson.clone()]);

        let onto_itself = drop_at("Scarlet", 1, 1, Some("Scarlet"), false);
        move_member(&mut set, &onto_itself).unwrap();
        assert_eq!(set.groups[0].members, [scarlet, crimson]);
    }

    #[test]
    fn a_character_moves_or_copies_to_another_group() {
        let mut set = set();
        let scarlet = member("Scarlet", 1);
        let crimson = member("Crimson", 3);

        create(&mut set, "Miners").unwrap();
        create(&mut set, "Fighters").unwrap();
        add(&mut set, 1, scarlet.clone()).unwrap();
        add(&mut set, 2, crimson.clone()).unwrap();

        let copy = drop_at("Scarlet", 1, 2, Some("Crimson"), true);
        move_member(&mut set, &copy).unwrap();
        assert_eq!(set.groups[0].members, [member("Scarlet", 1)]);
        assert_eq!(set.groups[1].members, [scarlet.clone(), crimson.clone()]);

        // A refused one changes nothing
        let again = drop_at("Scarlet", 1, 2, None, false);
        let error = move_member(&mut set, &again).unwrap_err();
        assert_eq!(error, "the group already has a character from Scarlet");
        assert_eq!(set.groups[0].members, [member("Scarlet", 1)]);
        assert_eq!(set.groups[1].members, [scarlet.clone(), crimson.clone()]);

        let to_the_miners = drop_at("Crimson", 2, 1, None, false);
        move_member(&mut set, &to_the_miners).unwrap();
        assert_eq!(set.groups[0].members, [scarlet.clone(), crimson]);
        assert_eq!(set.groups[1].members, [scarlet]);
    }

    #[test]
    fn groups_have_different_names() {
        let mut set = set();
        create(&mut set, "Miners").unwrap();
        create(&mut set, "Fighters").unwrap();

        assert!(create(&mut set, "miners").is_err());
        assert!(create(&mut set, "  ").is_err());
        assert!(rename(&mut set, 2, "MINERS").is_err());

        rename(&mut set, 1, "MINERS").unwrap();
        assert_eq!(set.groups[0].name, "MINERS");

        delete(&mut set, 1);
        create(&mut set, "Miners").unwrap();

        let ids: Vec<u32> = set.groups.iter().map(|group| group.id).collect();
        assert_eq!(ids, [2, 3]);
    }

    #[test]
    fn missing_characters_leave_their_groups() {
        let mut set = set();
        create(&mut set, "Miners").unwrap();
        add(&mut set, 1, member("Scarlet", 2)).unwrap();
        add(&mut set, 1, member("Crimson", 3)).unwrap();

        set.accounts[0] = account("Scarlet", &[1]);
        set.remove_missing_members();

        assert_eq!(set.groups[0].members, [member("Crimson", 3)]);
    }
}
