//! Runs the finished binary the way an administrator does.
#![allow(clippy::expect_used)]

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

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

fn command(dir: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_waterlemon"));
    command.args(args).current_dir(dir);
    command
}

/// Waits until the process has ended, but not forever.
fn has_ended(process: &mut Child) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(60) {
        if process.try_wait().expect("a process").is_some() {
            return true;
        }
        sleep(Duration::from_millis(20));
    }
    false
}

/// Runs the server in the given directory and waits for it to exit.
fn waterlemon(dir: &Path, args: &[&str]) -> Run {
    let mut process = command(dir, args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run the binary");
    let has_ended = has_ended(&mut process);
    if !has_ended {
        process.kill().expect("a running process");
    }
    let output = process.wait_with_output().expect("the output");
    assert!(has_ended, "the server does not stop");
    Run {
        code: output.status.code(),
        stdout: String::from_utf8(output.stdout).expect("stdout is UTF-8"),
        stderr: String::from_utf8(output.stderr).expect("stderr is UTF-8"),
    }
}

/// A server that runs until the end of the test.
struct RunningServer {
    process: Child,
    /// The console of the administrator, until it is closed
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
    /// Everything logged until the server started listening.
    log: String,
    address: String,
}

impl RunningServer {
    fn start(dir: &Path, args: &[&str]) -> Self {
        let mut process = command(dir, args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("run the binary");
        let stdin = process.stdin.take();
        let stdout = BufReader::new(process.stdout.take().expect("a piped stdout"));
        let mut server = Self {
            process,
            stdin,
            stdout,
            log: String::new(),
            address: String::new(),
        };
        while server.address.is_empty() {
            let start = server.log.len();
            let read = server.stdout.read_line(&mut server.log);
            assert_ne!(read.expect("UTF-8"), 0, "it stopped:\n{}", server.log);
            if let Some((_, address)) = server.log[start..].split_once("listening on ") {
                server.address = address.trim_end().to_owned();
            }
        }
        server
    }

    fn type_line(&mut self, line: &[u8]) {
        let console = self.stdin.as_mut().expect("an open console");
        console.write_all(line).expect("the server reads");
        console.write_all(b"\n").expect("the server reads");
    }

    /// Waits until the server has ended and returns its exit code. Its console
    /// stays open.
    fn wait(&mut self) -> Option<i32> {
        assert!(has_ended(&mut self.process), "the server does not stop");
        let rest = self.stdout.read_to_string(&mut self.log);
        rest.expect("stdout is UTF-8");
        self.process.wait().expect("an ended process").code()
    }

    /// Asks for the status like the client's server list, then pings.
    fn status(&self) -> String {
        let mut stream = TcpStream::connect(&self.address).expect("the server accepts connections");
        stream
            .set_read_timeout(Some(Duration::from_secs(60)))
            .expect("a socket option");
        stream
            .write_all(b"\x10\x00\x89\x06\x09localhost\x63\xDD\x01\x01\x00\x09\x01\0\0\0\0\0\0\0\0")
            .expect("the server reads");
        let mut received = Vec::new();
        stream
            .read_to_end(&mut received)
            .expect("the server answers and disconnects");
        String::from_utf8_lossy(&received).into_owned()
    }
}

impl Drop for RunningServer {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
        let _ = self.stdout.read_to_string(&mut self.log);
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
    // If an argument was ignored, this file would cause exit code 1.
    let dir = workdir("usage", &[("server.toml", "[invalid]")]);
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
fn server_list_shows_the_configured_server() {
    let dir = workdir(
        "default_config",
        &[(
            "server.toml",
            "[network]\naddress = \"localhost:0\"\n\n[players]\nmax = 7\n\n[status]\nmotd = \"From server.toml\"\n",
        )],
    );

    let server = RunningServer::start(&dir, &[]);

    assert_contains(&server.log, &["26.3", "777", "server.toml", "127.0.0.1:"]);
    assert_contains(
        &server.status(),
        &[
            r#""version":{"name":"26.3","protocol":777}"#,
            r#""players":{"max":7,"online":0}"#,
            r#""description":"From server.toml""#,
        ],
    );
}

#[test]
fn config_option_selects_another_file() {
    let dir = workdir(
        "config_option",
        &[
            ("server.toml", "[invalid]"),
            (
                "other.toml",
                "[network]\naddress = \"127.0.0.1:0\"\n\n[status]\nmotd = \"From other.toml\"\n",
            ),
        ],
    );
    for args in [
        &["--config", "other.toml"][..],
        &["-c", "other.toml"],
        &["--config=other.toml"],
    ] {
        let server = RunningServer::start(&dir, args);

        assert_contains(&server.log, &["other.toml"]);
        assert_contains(&server.status(), &["From other.toml"]);
    }
}

#[test]
fn players_are_verified_unless_offline_mode_is_enabled() {
    // The first packet after a login request: ID 1 asks for encryption, 3
    // announces compression.
    for (test, setting, first_packet) in [
        ("online_mode", "", 1),
        ("offline_mode", "online_mode = false\n", 3),
    ] {
        let config = format!("[network]\naddress = \"127.0.0.1:0\"\n{setting}");
        let dir = workdir(test, &[("server.toml", &config)]);
        let server = RunningServer::start(&dir, &[]);

        assert_eq!(
            server.log.contains("WARN"),
            first_packet == 3,
            "{}",
            server.log
        );
        let mut stream =
            TcpStream::connect(&server.address).expect("the server accepts connections");
        stream
            .write_all(b"\x10\x00\x89\x06\x09localhost\x63\xDD\x02\x13\x00\x01a0123456789ABCDEF")
            .expect("the server reads");
        let mut start = [0; 5];
        stream.read_exact(&mut start).expect("an answer");
        // The length of an encryption request takes two bytes.
        let id = if first_packet == 1 {
            start[2]
        } else {
            start[1]
        };
        assert_eq!(id, first_packet, "{start:x?}");
    }
}

#[test]
fn world_is_created_once_and_opened_again() {
    let config = "[network]\naddress = \"127.0.0.1:0\"\n\n\
        [world]\ndirectory = \"my world\"\ngenerator = \"flat\"\n";
    let dir = workdir("world", &[("server.toml", config)]);
    // The last run of the test left it.
    let _ = fs::remove_dir_all(dir.join("my world"));

    let server = RunningServer::start(&dir, &[]);
    assert_contains(&server.log, &["created a new world", "my world", "Flat"]);
    assert!(dir.join("my world/level.dat").exists());

    // Two servers would overwrite each other's changes.
    let second = waterlemon(&dir, &[]);
    assert_eq!(second.code, Some(1), "{}", second.stdout);
    assert_contains(
        &second.stderr,
        &["cannot open", "another program", "my world"],
    );
    drop(server);

    let server = RunningServer::start(&dir, &[]);
    assert!(!server.log.contains("created"), "{}", server.log);
    assert_contains(&server.log, &["my world"]);
}

#[test]
fn world_is_saved_when_the_server_is_stopped() {
    use waterlemon_world::{Generator, Storage};

    let config = "[network]\naddress = \"127.0.0.1:0\"\n\n[world]\ngenerator = \"flat\"\n";
    let dir = workdir("stopped", &[("server.toml", config)]);
    let _ = fs::remove_dir_all(dir.join("world"));
    let mut last_time = 0;
    // Tests cannot send signals on Windows without unsafe code.
    let ways = if cfg!(unix) {
        &["stop", "-INT", "-TERM"][..]
    } else {
        &["stop"]
    };
    for way in ways {
        let mut server = RunningServer::start(&dir, &[]);
        // The world gets older. It is saved regularly only after a minute.
        sleep(Duration::from_secs(1));
        if way.starts_with('-') {
            let id = server.process.id().to_string();
            let kill = Command::new("kill").args([*way, &id]).status();
            assert!(kill.expect("run kill").success());
        } else {
            server.type_line(way.as_bytes());
        }
        assert_eq!(server.wait(), Some(0), "{way}");
        assert_contains(&server.log, &["stopping", "saving the world", "stopped"]);

        let (storage, level) =
            Storage::open(&dir.join("world"), Generator::Flat).expect("a saved world");
        assert!(level.time > last_time, "{way}: {}", level.time);
        last_time = level.time;
        storage.close(Vec::new(), &level).expect("a working disk");
    }
}

#[test]
fn administrator_can_type_commands() {
    let config = "[network]\naddress = \"127.0.0.1:0\"\nonline_mode = false\n\n\
        [world]\ngenerator = \"flat\"\n\n[roles]\nhelper = [\"command.kick\"]\n";
    let dir = workdir("console", &[("server.toml", config)]);
    // The last run of the test left it.
    let _ = fs::remove_file(dir.join("players.toml"));

    let mut server = RunningServer::start(&dir, &[]);
    for line in [
        // This is not text, but it does no harm.
        &b"\xff\xfe"[..],
        b"role add Player_1 helper",
        b"/op Player_2",
        b"nonsense",
        b"stop",
    ] {
        server.type_line(line);
    }
    assert_eq!(server.wait(), Some(0));
    assert_contains(
        &server.log,
        &[
            "Player_1 has the role helper now",
            "Player_2 has the role admin now",
            "nonsense<--[HERE]",
        ],
    );
    let players = fs::read_to_string(dir.join("players.toml")).expect("the saved players");
    assert_contains(&players, &["Player_1", "helper", "Player_2", "admin"]);

    // The next run knows them. A service has no input at all.
    let mut server = RunningServer::start(&dir, &[]);
    server.type_line(b"role list Player_2");
    drop(server.stdin.take());
    sleep(Duration::from_millis(500));
    assert_contains(&server.status(), &["777"]);
    let mut line = String::new();
    while !line.contains("Player_2") {
        line.clear();
        let read = server.stdout.read_line(&mut line);
        assert_ne!(read.expect("UTF-8"), 0);
    }
    assert_contains(&line, &["Player_2 has these roles: admin"]);
}

#[test]
fn damaged_players_file_stops_startup_and_is_not_changed() {
    let players = "[players.nobody]\nname = \"Player_1\"\n";
    let dir = workdir(
        "damaged_players",
        &[
            ("server.toml", "[network]\naddress = \"127.0.0.1:0\"\n"),
            ("players.toml", players),
        ],
    );

    let run = waterlemon(&dir, &[]);

    assert_eq!(run.code, Some(1), "{}", run.stdout);
    assert_contains(&run.stderr, &["players.toml", "line 1"]);
    let content = fs::read_to_string(dir.join("players.toml")).expect("the same file");
    assert_eq!(content, players);
    assert!(!dir.join("world").exists());
}

#[test]
fn new_world_gets_the_configured_or_a_random_seed() {
    let seed = |name: &str, setting: &str| {
        let config = format!("[network]\naddress = \"127.0.0.1:0\"\n\n[world]\n{setting}\n");
        let dir = workdir(name, &[("server.toml", &config)]);
        let _ = fs::remove_dir_all(dir.join("world"));
        let server = RunningServer::start(&dir, &[]);
        let (_, rest) = server.log.split_once("seed: ").expect("a seed in the log");
        let (seed, _) = rest.split_once(' ').expect("the end of the seed");
        seed.to_owned()
    };
    assert_eq!(seed("fixed_seed", "seed = -123"), "-123");
    assert_ne!(seed("random_seed_1", ""), seed("random_seed_2", ""));
}

#[test]
fn damaged_world_stops_startup_and_is_not_changed() {
    let config = "[network]\naddress = \"127.0.0.1:0\"\n";
    let dir = workdir("damaged_world", &[("server.toml", config)]);
    fs::create_dir_all(dir.join("world")).expect("create the test directory");
    let level = dir.join("world/level.dat");
    fs::write(&level, "not a level").expect("write the test file");

    let run = waterlemon(&dir, &[]);

    assert_eq!(run.code, Some(1), "{}", run.stdout);
    assert_contains(&run.stderr, &["cannot open", "level.dat", "damaged"]);
    let content = fs::read_to_string(&level).expect("the same file");
    assert_eq!(content, "not a level");
}

#[test]
fn occupied_port_stops_startup_with_readable_error() {
    let occupied = TcpListener::bind("127.0.0.1:0").expect("a free port");
    let address = occupied.local_addr().expect("a bound socket").to_string();
    let config = |level: &str| {
        format!("[network]\naddress = \"{address}\"\n\n[logging]\nlevel = \"{level}\"\n")
    };
    let dir = workdir(
        "occupied_port",
        &[
            ("info.toml", &config("info")),
            ("error.toml", &config("error")),
        ],
    );

    let info = waterlemon(&dir, &["--config", "info.toml"]);
    let error = waterlemon(&dir, &["--config", "error.toml"]);

    for run in [&info, &error] {
        assert_eq!(run.code, Some(1), "{}", run.stdout);
        assert_contains(&run.stderr, &["Error: ", &address, "Caused by: "]);
    }
    // Both runs log the same messages, but only one of them shows INFO.
    assert_contains(&info.stdout, &["INFO"]);
    assert_eq!(error.stdout, "");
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

    let run = waterlemon(&dir, &["--config", "other.toml"]);

    assert_eq!(run.code, Some(1), "{}", run.stdout);
    assert_contains(&run.stderr, &["other.toml"]);
    assert!(!dir.join("other.toml").exists());
}

#[test]
fn first_start_creates_the_default_config() {
    let dir = workdir("first_start", &[]);
    let file = dir.join("server.toml");
    // The last run of the test left it.
    let _ = fs::remove_file(&file);

    // This server uses the default port. Whether that is free does not matter,
    // because the test only reads the log from before.
    let mut process = command(&dir, &[])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("run the binary");
    let log = BufReader::new(process.stdout.take().expect("a piped stdout"));
    let created = log
        .lines()
        .map(|line| line.expect("UTF-8"))
        .any(|line| line.contains("created") && line.contains("server.toml"));
    let _ = process.kill();
    let _ = process.wait();
    assert!(created);

    let config = fs::read_to_string(&file).expect("the created file");
    let default = "address = \"0.0.0.0:25565\"";
    assert_contains(&config, &[default]);
    let config = config.replace(default, "address = \"127.0.0.1:0\"");
    fs::write(&file, config).expect("a writable file");
    let server = RunningServer::start(&dir, &[]);
    assert_contains(&server.log, &["configuration loaded"]);
}
