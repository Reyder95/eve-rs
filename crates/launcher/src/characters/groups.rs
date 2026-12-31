//! Changing a server set's groups. None of this needs the server.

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
