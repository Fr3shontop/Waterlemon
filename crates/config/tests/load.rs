//! Loads the configuration from real files.
#![allow(clippy::expect_used)]

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use waterlemon_config::{Config, LogLevel};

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

#[test]
fn reads_every_setting_from_file() {
    let path = config_file(
        "every_setting.toml",
        b"[network]\naddress = \"127.0.0.1:25570\"\nonline_mode = false\n\n[status]\nmotd = \"A test\"\n\n[logging]\nlevel = \"debug\"\n",
    );

    let config = Config::load(&path).expect("valid file");

    assert_eq!(config.network.address.to_string(), "127.0.0.1:25570");
    assert!(!config.network.online_mode);
    assert_eq!(config.status.motd, "A test");
    assert_eq!(config.logging.level, LogLevel::Debug);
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
fn sample_config_shows_default_values() {
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../server.toml");

    let config = Config::load(&sample).expect("valid example file");

    assert_eq!(config, Config::default());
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
