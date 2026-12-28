//! Sprawdza wczytywanie konfiguracji z prawdziwych plików.
#![allow(clippy::expect_used)]

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use waterlemon_config::{Config, LogLevel};

/// Zapisuje plik konfiguracji testu i zwraca jego ścieżkę.
fn config_file(name: &str, content: &[u8]) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    fs::write(&path, content).expect("zapis pliku testowego");
    path
}

/// Wczytuje błędny plik i zwraca komunikat razem z przyczynami.
fn load_error(path: &Path) -> String {
    let error = Config::load(path).expect_err("plik powinien zostać odrzucony");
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
        b"[network]\naddress = \"127.0.0.1:25570\"\n\n[logging]\nlevel = \"debug\"\n",
    );

    let config = Config::load(&path).expect("poprawny plik");

    assert_eq!(config.network.address.to_string(), "127.0.0.1:25570");
    assert_eq!(config.logging.level, LogLevel::Debug);
}

#[test]
fn omitted_settings_use_defaults() {
    let path = config_file("empty.toml", b"");

    let config = Config::load(&path).expect("pusty plik jest poprawny");

    assert_eq!(config.network.address.to_string(), "0.0.0.0:25565");
    assert_eq!(config.logging.level, LogLevel::Info);
}

#[test]
fn sample_config_shows_default_values() {
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../server.toml");

    let config = Config::load(&sample).expect("poprawny plik przykładowy");

    assert_eq!(config, Config::default());
}

#[test]
fn invalid_settings_are_rejected_with_location_and_reason() {
    // Ostatnia kolumna: numer linii i fragment wyjaśniający problem.
    let cases = [
        (
            "logging_key",
            "[logging]\nlvl = \"info\"\n",
            ["line 2", "lvl"],
        ),
        ("syntax", "[network]\naddress = \n", ["line 2", "address ="]),
        ("section", "[netwrok]\n", ["line 1", "netwrok"]),
        (
            "key",
            "[network]\nadres = \"[::]:1\"\n",
            ["line 2", "adres"],
        ),
        ("type", "[network]\naddress = 25565\n", ["line 2", "string"]),
        (
            "host",
            "[network]\naddress = \"localhost:1\"\n",
            ["line 2", "0.0.0.0:25565"],
        ),
        (
            "no_port",
            "[network]\naddress = \"127.0.0.1\"\n",
            ["line 2", "0.0.0.0:25565"],
        ),
        (
            "port",
            "[network]\naddress = \"[::]:65536\"\n",
            ["line 2", "0.0.0.0:25565"],
        ),
        (
            "level",
            "[logging]\nlevel = \"verbose\"\n",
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
                "{name}: brak {fragment:?} w: {message}"
            );
        }
    }
}

#[test]
fn missing_file_error_names_the_path() {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join("nie_istnieje.toml");

    assert!(load_error(&path).contains(&path.display().to_string()));
}

#[test]
fn file_that_is_not_utf8_is_rejected() {
    // UTF-16, czyli tak, jak zapisuje pliki `>` w PowerShell 5.1.
    let path = config_file("utf16.toml", b"\xff\xfe[\0l\0o\0g\0g\0i\0n\0g\0]\0");

    assert!(load_error(&path).contains(&path.display().to_string()));
}
