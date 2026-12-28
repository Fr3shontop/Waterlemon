//! Runs the finished binary the way an administrator does.
#![allow(clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

/// Creates a separate working directory with the given files for a test.
fn workdir(test: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(test);
    fs::create_dir_all(&dir).expect("create the test directory");
    for (name, content) in files {
        fs::write(dir.join(name), content).expect("write the test file");
    }
    dir
}

/// Runs the server in the given directory and waits for it to exit.
fn waterlemon(dir: &Path, args: &[&str]) -> Run {
    let output = Command::new(env!("CARGO_BIN_EXE_waterlemon"))
        .args(args)
        .current_dir(dir)
        .output()
        .expect("run the binary");
    Run {
        code: output.status.code(),
        stdout: String::from_utf8(output.stdout).expect("stdout is UTF-8"),
        stderr: String::from_utf8(output.stderr).expect("stderr is UTF-8"),
    }
}

#[track_caller]
fn assert_contains(text: &str, fragments: &[&str]) {
    for fragment in fragments {
        assert!(text.contains(fragment), "missing {fragment:?} in:\n{text}");
    }
}

#[test]
fn version_names_server_and_target_game_version() {
    let dir = workdir("version", &[]);
    for flag in ["--version", "-V"] {
        let run = waterlemon(&dir, &[flag]);

        assert_eq!(run.code, Some(0));
        assert_contains(
            &run.stdout,
            &["waterlemon", env!("CARGO_PKG_VERSION"), "26.3", "777"],
        );
    }
}

#[test]
fn help_lists_every_option_and_default_config_path() {
    let dir = workdir("help", &[]);
    for flag in ["--help", "-h"] {
        let run = waterlemon(&dir, &[flag]);

        assert_eq!(run.code, Some(0));
        assert_contains(
            &run.stdout,
            &["--config", "--help", "--version", "server.toml"],
        );
    }
}

#[test]
fn usage_errors_exit_with_code_2_and_point_to_help() {
    // The directory has a valid file, so an ignored argument would exit with 0.
    let dir = workdir("usage", &[("server.toml", "")]);
    for args in [
        &["--port"][..],
        &["server.toml"],
        &["--config"],
        &["--config="],
        &["--config", ""],
    ] {
        let run = waterlemon(&dir, args);

        assert_eq!(run.code, Some(2), "{args:?}: {}", run.stderr);
        assert_eq!(run.stdout, "", "{args:?}");
        assert_contains(&run.stderr, &["--help"]);
    }
}

#[test]
fn starts_with_server_toml_from_current_directory() {
    let dir = workdir(
        "default_config",
        &[("server.toml", "[network]\naddress = \"127.0.0.1:25571\"\n")],
    );

    let run = waterlemon(&dir, &[]);

    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_contains(
        &run.stdout,
        &["26.3", "777", "server.toml", "127.0.0.1:25571"],
    );
}

#[test]
fn config_option_selects_another_file() {
    let dir = workdir(
        "config_option",
        &[
            ("server.toml", "[network]\naddress = \"127.0.0.1:25571\"\n"),
            ("other.toml", "[network]\naddress = \"127.0.0.1:25572\"\n"),
        ],
    );
    for args in [
        &["--config", "other.toml"][..],
        &["-c", "other.toml"],
        &["--config=other.toml"],
    ] {
        let run = waterlemon(&dir, args);

        assert_eq!(run.code, Some(0), "{args:?}: {}", run.stderr);
        assert_contains(&run.stdout, &["other.toml", "127.0.0.1:25572"]);
    }
}

#[test]
fn log_level_hides_less_important_messages() {
    let dir = workdir(
        "log_level",
        &[
            ("info.toml", "[logging]\nlevel = \"info\"\n"),
            ("warn.toml", "[logging]\nlevel = \"warn\"\n"),
            ("error.toml", "[logging]\nlevel = \"error\"\n"),
        ],
    );

    let info = waterlemon(&dir, &["--config", "info.toml"]).stdout;
    let warn = waterlemon(&dir, &["--config", "warn.toml"]).stdout;
    let error = waterlemon(&dir, &["--config", "error.toml"]).stdout;

    assert_contains(&info, &["INFO", "WARN"]);
    assert!(warn.contains("WARN") && !warn.contains("INFO"), "{warn}");
    assert_eq!(error, "");
}

#[test]
fn invalid_config_stops_startup_with_readable_error() {
    let dir = workdir(
        "invalid_config",
        &[("server.toml", "[network]\naddress = \"localhost\"\n")],
    );

    let run = waterlemon(&dir, &[]);

    assert_eq!(run.code, Some(1), "{}", run.stdout);
    assert_eq!(run.stdout, "");
    assert_contains(&run.stderr, &["server.toml", "line 2", "`localhost`"]);
}

#[test]
fn missing_config_stops_startup_with_readable_error() {
    let dir = workdir("missing_config", &[]);

    let run = waterlemon(&dir, &[]);

    assert_eq!(run.code, Some(1), "{}", run.stdout);
    assert_contains(&run.stderr, &["server.toml"]);
}
