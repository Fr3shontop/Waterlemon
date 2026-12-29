//! Loads the configuration from real files.
#![allow(clippy::expect_used)]

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use waterlemon_config::{
    Config, GameMode, Generator, LogLevel, Logging, Network, Players, Status, World,
};

/// Writes a test configuration file and returns its path.
fn config_file(name: &str, content: &[u8]) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    fs::write(&path, content).expect("write the test file");
    path
}

/// Loads an invalid file and returns the message with all its causes.
fn load_error(path: &Path) -> String {
    let error = Config::load(path).expect_err("the file should be rejected");
    let mut message = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        message.push_str(&format!("\n{cause}"));
        source = cause.source();
    }
    message
}

/// Returns the path of a file that does not exist.
fn missing_file(name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    // The last run of the test may have left it.
    let _ = fs::remove_file(&path);
    path
}

#[test]
fn missing_file_is_created_with_the_default_settings() {
    let path = missing_file("created.toml");

    let (config, created) = Config::load_or_create(&path).expect("a writable directory");
    assert!(created);
    assert_eq!(config, Config::default());

    let (config, created) = Config::load_or_create(&path).expect("a valid file");
    assert!(!created);
    assert_eq!(config, Config::default());
}

#[test]
fn every_setting_of_the_created_file_can_be_changed() {
    let path = missing_file("changed.toml");
    Config::load_or_create(&path).expect("a writable directory");
    let mut text = fs::read_to_string(&path).expect("the created file");
    for (default, changed) in [
        (r#"address = "0.0.0.0:25565""#, r#"address = "[::1]:25570""#),
        ("online_mode = true", "online_mode = false"),
        ("max = 100", "max = 5"),
        ("view_distance = 10", "view_distance = 32"),
        (r#"game_mode = "survival""#, r#"game_mode = "creative""#),
        (
            r#"default = ["server.join", "command.help", "command.list", "command.msg"]"#,
            r#"default = ["command.help"]"#,
        ),
        (r#"admin = ["*"]"#, "admin = [\"command.*\"]\nhelper = []"),
        (r#"directory = "world""#, r"directory = 'C:\my\world'"),
        (r#"generator = "terrain""#, r#"generator = "flat""#),
        (r#"seed = """#, "seed = -7"),
        (r#"motd = "A Waterlemon server""#, r#"motd = "Zażółć""#),
        (r#"level = "info""#, r#"level = "debug""#),
    ] {
        assert_eq!(text.matches(default).count(), 1, "{default}");
        text = text.replace(default, changed);
    }
    let expected = Config {
        network: Network {
            address: "[::1]:25570".into(),
            online_mode: false,
        },
        players: Players {
            max: 5,
            view_distance: 32,
            game_mode: GameMode::Creative,
        },
        roles: toml::from_str("default = ['command.help']\nadmin = ['command.*']\nhelper = []")
            .expect("valid roles"),
        world: World {
            directory: r"C:\my\world".into(),
            generator: Generator::Flat,
            seed: Some(-7),
        },
        status: Status {
            motd: "Zażółć".into(),
        },
        logging: Logging {
            level: LogLevel::Debug,
        },
    };

    // Editors on Windows may add a byte order mark and other line endings.
    let from_windows = format!("\u{feff}{}", text.replace('\n', "\r\n"));
    for text in [text, from_windows] {
        fs::write(&path, text).expect("a writable file");
        let (config, created) = Config::load_or_create(&path).expect("a valid file");
        assert!(!created);
        assert_eq!(config, expected);
    }
}

#[test]
fn invalid_file_is_not_replaced() {
    let content = b"[players]\nmax = many\n";
    let path = config_file("not_replaced.toml", content);

    assert!(Config::load_or_create(&path).is_err());

    assert_eq!(fs::read(&path).expect("the same file"), content);
}

#[test]
fn error_names_the_file_that_cannot_be_created() {
    let path = missing_file("no such directory/server.toml");

    let error = Config::load_or_create(&path).expect_err("no directory");

    let message = error.to_string();
    assert!(message.contains("create"), "{message}");
    assert!(message.contains(&path.display().to_string()), "{message}");
}

#[test]
fn omitted_settings_use_defaults() {
    let path = config_file("empty.toml", b"");

    let config = Config::load(&path).expect("an empty file is valid");

    assert_eq!(config.network.address.to_string(), "0.0.0.0:25565");
    assert!(
        config.network.online_mode,
        "players are verified by default"
    );
    assert_eq!(config.players.max, 100);
    assert_eq!(config.players.view_distance, 10);
    assert_eq!(config.players.game_mode, GameMode::Survival);
    let roles: Vec<_> = config.roles.names().collect();
    assert_eq!(roles, ["admin", "default", "moderator"]);
    assert!(config.roles.everybody_may("server.join"));
    assert!(!config.roles.everybody_may("command.stop"));
    assert_eq!(config.world.directory, Path::new("world"));
    assert_eq!(config.world.generator, Generator::Terrain);
    assert_eq!(config.world.seed, None);
    assert_eq!(config.status.motd, "A Waterlemon server");
    assert_eq!(config.logging.level, LogLevel::Info);
}

#[test]
fn address_can_be_a_host_name_or_an_ip() {
    for address in ["localhost:25565", "mc.example.com:25565", "[::]:25565"] {
        let content = format!("[network]\naddress = \"{address}\"\n");
        let path = config_file("address.toml", content.as_bytes());

        let config = Config::load(&path).expect("valid file");

        assert_eq!(config.network.address.to_string(), address);
    }
}

#[test]
fn seed_can_be_a_number_or_a_text() {
    for (seed, expected) in [
        ("5", Some(5)),
        ("'-6'", Some(-6)),
        ("' 9223372036854775807 '", Some(i64::MAX)),
        ("'  '", None),
        // Results of `String.hashCode` in Java.
        ("'hello'", Some(99_162_322)),
        ("'Waterlemon seed'", Some(-12_292_171)),
        ("'zażółć 🍉'", Some(1_000_677_098)),
    ] {
        let content = format!("[world]\nseed = {seed}\n");
        let path = config_file("seed.toml", content.as_bytes());
        let config = Config::load(&path).expect("valid file");
        assert_eq!(config.world.seed, expected, "{seed}");
    }
}

#[test]
fn invalid_settings_are_rejected_with_location_and_reason() {
    // Last column: the line number and a fragment that explains the problem.
    let address = |text: &str| format!("[network]\naddress = {text}\n");
    let cases = [
        ("syntax", address(""), ["line 2", "address ="]),
        ("section", "[netwrok]\n".into(), ["line 1", "netwrok"]),
        (
            "network_key",
            "[network]\nadres = \"[::]:1\"\n".into(),
            ["line 2", "adres"],
        ),
        (
            "players_key",
            "[players]\nmx = 1\n".into(),
            ["line 2", "mx"],
        ),
        (
            "game_mode",
            "[players]\ngame_mode = \"hardcore\"\n".into(),
            ["line 2", "spectator"],
        ),
        (
            "permission",
            "[roles]\ndefault = [\"server.join\", \"Kick\"]\n".into(),
            ["line 2", "`Kick`"],
        ),
        ("world_key", "[world]\nsed = 1\n".into(), ["line 2", "sed"]),
        (
            "seed",
            "[world]\nseed = 1.5\n".into(),
            ["line 2", "a number or a text"],
        ),
        (
            "generator",
            "[world]\ngenerator = \"void\"\n".into(),
            ["line 2", "terrain"],
        ),
        (
            "directory",
            "[world]\ndirectory = \"\"\n".into(),
            ["line 2", "empty"],
        ),
        (
            "status_key",
            "[status]\nmodt = \"\"\n".into(),
            ["line 2", "modt"],
        ),
        (
            "logging_key",
            "[logging]\nlvl = \"info\"\n".into(),
            ["line 2", "lvl"],
        ),
        ("type", address("25565"), ["line 2", "string"]),
        (
            "no_port",
            address("\"localhost\""),
            ["line 2", "0.0.0.0:25565"],
        ),
        (
            "no_host",
            address("\":25565\""),
            ["line 2", "0.0.0.0:25565"],
        ),
        (
            "bad_port",
            address("\"localhost:65536\""),
            ["line 2", "0.0.0.0:25565"],
        ),
        (
            "ipv6_without_brackets",
            address("\"::1:25565\""),
            ["line 2", "0.0.0.0:25565"],
        ),
        (
            "too_many_players",
            "[players]\nmax = 65536\n".into(),
            ["line 2", "0 to 65535"],
        ),
        (
            "fewer_than_no_players",
            "[players]\nmax = -1\n".into(),
            ["line 2", "0 to 65535"],
        ),
        (
            "short_view",
            "[players]\nview_distance = 1\n".into(),
            ["line 2", "2 to 32"],
        ),
        (
            "far_view",
            "[players]\nview_distance = 33\n".into(),
            ["line 2", "2 to 32"],
        ),
        (
            "level",
            "[logging]\nlevel = \"verbose\"\n".into(),
            ["line 2", "trace"],
        ),
    ];

    for (name, content, expected) in cases {
        let path = config_file(&format!("invalid_{name}.toml"), content.as_bytes());

        let message = load_error(&path);

        assert!(
            message.contains(&path.display().to_string()),
            "{name}: {message}"
        );
        for fragment in expected {
            assert!(
                message.contains(fragment),
                "{name}: missing {fragment:?} in: {message}"
            );
        }
    }
}

#[test]
fn missing_file_error_names_the_path() {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join("does_not_exist.toml");

    assert!(load_error(&path).contains(&path.display().to_string()));
}

#[test]
fn file_that_is_not_utf8_is_rejected() {
    // UTF-16, which is what `>` writes in PowerShell 5.1.
    let path = config_file("utf16.toml", b"\xff\xfe[\0l\0o\0g\0g\0i\0n\0g\0]\0");

    assert!(load_error(&path).contains(&path.display().to_string()));
}
