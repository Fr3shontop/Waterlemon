//! Roles, the file with the players and mistakes in both.

#![allow(clippy::expect_used)]

use std::fs;
use std::path::PathBuf;

use serde::Deserialize;
use tempfile::TempDir;
use uuid::Uuid;
use waterlemon_permissions::{Ban, LoadError, Permissions, Roles};

const ADMIN: Uuid = Uuid::from_u128(1);
const PLAYER: Uuid = Uuid::from_u128(2);

fn roles(text: &str) -> Result<Roles, String> {
    #[derive(Deserialize)]
    struct Config {
        roles: Roles,
    }
    let config: Result<Config, _> = toml::from_str(&format!("[roles]\n{text}"));
    config
        .map(|config| config.roles)
        .map_err(|error| error.to_string())
}

fn test_dir() -> (TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let file = dir.path().join("players.toml");
    (dir, file)
}

fn permissions(roles_text: &str) -> (Permissions, TempDir) {
    let (dir, file) = test_dir();
    let roles = roles(roles_text).expect("valid roles");
    let permissions = Permissions::load(file, roles).expect("no file is fine");
    (permissions, dir)
}

#[test]
fn roles_give_single_permissions_groups_or_everything() {
    let (mut permissions, _dir) = permissions(
        r#"
        default = ["server.join"]
        helper = ["command.kick", "shop.price.*"]
        boss = ["*"]
        "#,
    );
    for (role, name) in [("helper", "Player_1"), ("boss", "Player_2")] {
        let id = if role == "boss" { ADMIN } else { PLAYER };
        assert!(permissions.add_role(id, name, role));
    }
    let nobody = Uuid::from_u128(3);
    for (permission, everybody, helper) in [
        ("server.join", true, true),
        ("command.kick", false, true),
        ("command.kick.all", false, false),
        ("command.kic", false, false),
        ("command", false, false),
        ("shop.price", false, false),
        ("shop.price.set", false, true),
        ("shop.price.set.all", false, true),
        ("shop.prices", false, false),
    ] {
        assert_eq!(
            permissions.allows(nobody, permission),
            everybody,
            "{permission}"
        );
        assert_eq!(
            permissions.allows(PLAYER, permission),
            helper,
            "{permission}"
        );
        assert!(permissions.allows(ADMIN, permission), "{permission}");
    }
}

#[test]
fn some_roles_exist_without_a_configuration() {
    let (mut permissions, _dir) = permissions(r#"moderator = ["command.kick"]"#);
    let names: Vec<_> = permissions.roles().names().collect();
    assert_eq!(names, ["admin", "default", "moderator"]);

    for permission in ["server.join", "command.help", "command.list", "command.msg"] {
        assert!(permissions.allows(PLAYER, permission), "{permission}");
    }
    assert!(!permissions.allows(PLAYER, "command.stop"));
    assert!(permissions.add_role(ADMIN, "Player_1", "admin"));
    assert!(permissions.allows(ADMIN, "command.stop"));

    // The configuration replaces the permissions of a role.
    assert!(permissions.add_role(PLAYER, "Player_2", "moderator"));
    assert!(permissions.allows(PLAYER, "command.kick"));
    assert!(!permissions.allows(PLAYER, "command.ban"));
}

#[test]
fn roles_can_contain_others() {
    let (mut permissions, _dir) = permissions(
        r#"
        chief = ["command.*", "shop.price.set"]
        kicker = ["command.kick"]
        commander = ["command.*"]
        seller = ["shop.price.*"]
        "#,
    );
    assert!(permissions.add_role(PLAYER, "Player_1", "chief"));
    assert!(permissions.add_role(ADMIN, "Player_2", "admin"));
    let roles = ["default", "kicker", "commander", "seller", "admin", "old"];
    let covered = |player| roles.map(|role| permissions.covers(player, role));
    // A role that does not exist gives nothing.
    assert_eq!(covered(PLAYER), [true, true, true, false, false, true]);
    assert_eq!(covered(ADMIN), [true; 6]);
    let admins: Vec<_> = permissions.with_role("admin").collect();
    assert_eq!(admins, ["Player_2"]);
}

#[test]
fn mistakes_in_roles_are_explained() {
    for (text, message) in [
        (
            r#"helper = ["command.Kick"]"#,
            "invalid permission `command.Kick`",
        ),
        (r#"helper = [""]"#, "invalid permission ``"),
        (r#"helper = ["*.kick"]"#, "invalid permission `*.kick`"),
        (
            r#"helper = ["command.*.all"]"#,
            "invalid permission `command.*.all`",
        ),
        (
            r#"helper = ["command..kick"]"#,
            "invalid permission `command..kick`",
        ),
        (r#"helper = ["command."]"#, "invalid permission `command.`"),
        (r#"helper = [".kick"]"#, "invalid permission `.kick`"),
        (
            r#"helper = ["command kick"]"#,
            "invalid permission `command kick`",
        ),
        (
            r#"helper = ["-command.kick"]"#,
            "invalid permission `-command.kick`",
        ),
        (r#""the boss" = []"#, "invalid role name `the boss`"),
        (r#""" = []"#, "invalid role name ``"),
        ("helper = 5", "invalid type"),
    ] {
        let error = roles(text).expect_err(text);
        assert!(error.contains(message), "{error}");
        assert!(error.contains("line 2"), "{error}");
    }
}

#[test]
fn players_are_the_same_after_a_restart() {
    let (dir, file) = test_dir();
    let load = || Permissions::load(file.clone(), Roles::default()).expect("a valid file");
    let mut permissions = load();
    assert!(!file.exists());
    assert!(permissions.add_role(ADMIN, "Player_1", "admin"));
    assert!(!permissions.add_role(ADMIN, "Player_1", "admin"));
    let ban = Ban {
        reason: Some("\"griefing\"\n[players]\u{1F349}".into()),
        by: "Server".into(),
    };
    assert!(permissions.ban(PLAYER, "Player_2", ban.clone()));
    // The first reason stays.
    let other = Ban {
        reason: None,
        by: "Player_1".into(),
    };
    assert!(!permissions.ban(PLAYER, "Player_2", other));

    permissions.save().expect("a writable file");

    let mut permissions = load();
    assert_eq!(permissions.roles_of(ADMIN).collect::<Vec<_>>(), ["admin"]);
    assert_eq!(permissions.ban_of(PLAYER), Some(&ban));
    assert_eq!(permissions.ban_of(ADMIN), None);
    assert_eq!(
        permissions.banned().collect::<Vec<_>>(),
        [("Player_2", &ban)]
    );
    // Upper and lower case do not matter, like in vanilla.
    assert_eq!(permissions.find("player_2"), Some((PLAYER, "Player_2")));
    assert_eq!(permissions.find("Player_3"), None);
    assert_eq!(permissions.name(PLAYER), Some("Player_2"));

    // Names can change.
    permissions.rename(PLAYER, "Player_4");
    permissions.rename(Uuid::from_u128(3), "Player_3");
    assert_eq!(permissions.find("Player_2"), None);
    assert_eq!(permissions.find("Player_3"), None);
    permissions.save().expect("a writable file");
    let mut permissions = load();
    assert_eq!(permissions.name(PLAYER), Some("Player_4"));

    // Nothing is left of players without a role and a ban.
    assert!(permissions.pardon(PLAYER));
    assert!(!permissions.pardon(PLAYER));
    assert!(permissions.remove_role(ADMIN, "admin"));
    assert!(!permissions.remove_role(ADMIN, "admin"));
    permissions.save().expect("a writable file");
    let permissions = load();
    assert_eq!(permissions.find("Player_1"), None);
    assert_eq!(permissions.banned().count(), 0);
    assert_eq!(permissions.roles_of(ADMIN).count(), 0);

    // Only the file itself is left.
    let files = fs::read_dir(dir.path()).expect("a directory");
    assert_eq!(files.count(), 1);
}

#[test]
fn roles_that_no_longer_exist_give_nothing_but_are_kept() {
    let (_dir, file) = test_dir();
    let text = format!("[players.{PLAYER}]\nname = \"Player_2\"\nroles = [\"old\"]\n");
    fs::write(&file, text).expect("a writable directory");
    let mut permissions = Permissions::load(file.clone(), Roles::default()).expect("a valid file");
    assert!(permissions.allows(PLAYER, "server.join"));
    assert!(!permissions.allows(PLAYER, "command.kick"));

    assert!(permissions.add_role(PLAYER, "Player_2", "moderator"));
    permissions.save().expect("a writable file");
    let permissions = Permissions::load(file, Roles::default()).expect("a valid file");
    let roles: Vec<_> = permissions.roles_of(PLAYER).collect();
    assert_eq!(roles, ["moderator", "old"]);
}

/// Otherwise banned players could join after a mistake in the file.
#[test]
fn damaged_files_are_not_ignored() {
    for text in [
        "nonsense",
        "[players.1]\nname = \"a\"",
        "[players.00000000-0000-0000-0000-000000000002]\nroles = []",
        "[players.00000000-0000-0000-0000-000000000002]\nname = \"a\"\nbanned = true",
        "[bans]",
    ] {
        let (_dir, file) = test_dir();
        fs::write(&file, text).expect("a writable directory");
        let result = Permissions::load(file.clone(), Roles::default());
        let Err(error @ LoadError::Invalid { .. }) = result else {
            panic!("{text} is accepted");
        };
        assert!(error.to_string().contains("players.toml"), "{error}");
        assert_eq!(fs::read_to_string(&file).expect("the same file"), text);
    }
}

#[test]
fn only_changes_are_saved() {
    let (_dir, file) = test_dir();
    let mut permissions =
        Permissions::load(file.clone(), Roles::default()).expect("no file is fine");
    assert!(!permissions.pardon(PLAYER));
    assert!(!permissions.remove_role(PLAYER, "admin"));
    permissions.rename(PLAYER, "Player_2");
    permissions.save().expect("nothing to do");
    assert!(!file.exists());

    assert!(permissions.add_role(PLAYER, "Player_2", "admin"));
    permissions.save().expect("a writable file");
    fs::remove_file(&file).expect("the new file");
    assert!(!permissions.add_role(PLAYER, "Player_2", "admin"));
    permissions.rename(PLAYER, "Player_2");
    permissions.save().expect("nothing to do");
    assert!(!file.exists());
}

#[test]
fn changes_count_before_they_can_be_saved() {
    let (dir, file) = test_dir();
    let load = || Permissions::load(file.clone(), Roles::default()).expect("a valid file");
    let mut permissions = load();
    // The new content is written here at first.
    let new = dir.path().join("players.toml_new");
    fs::create_dir(&new).expect("a writable directory");

    let ban = Ban {
        reason: None,
        by: "Server".into(),
    };
    assert!(permissions.ban(PLAYER, "Player_2", ban));
    let error = permissions.save().expect_err("the file cannot be written");
    assert!(error.to_string().contains("players.toml"), "{error}");
    assert!(permissions.ban_of(PLAYER).is_some());

    // The next time it works.
    fs::remove_dir(new).expect("an empty directory");
    permissions.save().expect("a writable file");
    assert!(load().ban_of(PLAYER).is_some());
}
