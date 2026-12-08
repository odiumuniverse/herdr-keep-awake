//! Runs the built binary the way herdr runs an event hook: with the plugin
//! environment, a stub herdr CLI and a stub caffeinate, reading its output to
//! the end as herdr does before it counts the hook as finished.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_herdr-keep-awake");

struct Run {
    status: ExitStatus,
    stdout: String,
    stderr: String,
}

/// One test's directory: its own copy of the stub caffeinate (so holders of
/// tests running side by side never match each other), the agent list the
/// stub herdr prints, and the plugin state directory.
struct Fixture {
    dir: PathBuf,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "herdr-keep-awake-test-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("state")).unwrap();
        std::fs::copy(stub("stub_caffeinate.sh"), dir.join("caffeinate")).unwrap();
        Fixture { dir }
    }

    fn agents(&self, statuses: &[&str]) {
        let agents = statuses
            .iter()
            .enumerate()
            .map(|(i, status)| {
                format!(r#"{{"agent":"claude","agent_status":"{status}","pane_id":"w1:p{i}"}}"#)
            })
            .collect::<Vec<_>>()
            .join(",");
        std::fs::write(
            self.dir.join("agents.json"),
            format!(
                r#"{{"id":"cli:agent:list","result":{{"agents":[{agents}],"type":"agent_list"}}}}"#
            ),
        )
        .unwrap();
    }

    fn sync(&self) -> Run {
        self.run(&[])
    }

    /// A command with the environment herdr gives a hook, pointed at the stubs.
    fn command(&self, program: impl AsRef<std::ffi::OsStr>) -> Command {
        let mut command = Command::new(program);
        command
            .env("HERDR_BIN_PATH", stub("stub_herdr.sh"))
            .env("HERDR_PLUGIN_STATE_DIR", self.dir.join("state"))
            .env("HERDR_KEEP_AWAKE_CAFFEINATE", self.dir.join("caffeinate"))
            .env("STUB_AGENTS", self.dir.join("agents.json"));
        command
    }

    fn run(&self, extra_env: &[(&str, &str)]) -> Run {
        let mut child = self
            .command(BIN)
            .arg("sync")
            .envs(extra_env.iter().copied())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut out = child.stdout.take().unwrap();
        let mut err = child.stderr.take().unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut stdout = String::new();
            let mut stderr = String::new();
            let _ = out.read_to_string(&mut stdout);
            let _ = err.read_to_string(&mut stderr);
            let _ = tx.send((stdout, stderr));
        });
        let (stdout, stderr) = rx
            .recv_timeout(Duration::from_secs(10))
            .expect("sync kept its output open: herdr would count the hook as running");
        Run {
            status: child.wait().unwrap(),
            stdout,
            stderr,
        }
    }

    /// Every stub caffeinate started so far: (pid, args).
    fn starts(&self) -> Vec<(u32, String)> {
        let log = std::fs::read_to_string(self.dir.join("starts.log")).unwrap_or_default();
        log.lines()
            .map(|line| {
                let (pid, args) = line.split_once(' ').unwrap_or((line, ""));
                (pid.parse().unwrap(), args.to_string())
            })
            .collect()
    }

    fn wait_for_starts(&self, count: usize) -> Vec<(u32, String)> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let starts = self.starts();
            if starts.len() >= count || Instant::now() > deadline {
                return starts;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// The starts once a stray second holder would have had time to log.
    fn starts_after_grace(&self) -> Vec<(u32, String)> {
        std::thread::sleep(Duration::from_millis(500));
        self.starts()
    }

    /// Pids of stub caffeinates that are still running.
    fn holders(&self) -> Vec<u32> {
        self.starts()
            .into_iter()
            .map(|(pid, _)| pid)
            .filter(|pid| alive(*pid))
            .collect()
    }

    fn wait_for_no_holders(&self) -> Vec<u32> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let holders = self.holders();
            if holders.is_empty() || Instant::now() > deadline {
                return holders;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Fixture {
    /// Stops every stub caffeinate run from this fixture's directory, found by
    /// its command line: one started just before the drop may not have
    /// written to starts.log yet.
    fn drop(&mut self) {
        let caffeinate = self.dir.join("caffeinate").display().to_string();
        let ps = Command::new("ps")
            .args(["-axo", "pid=,command="])
            .output()
            .unwrap();
        for line in String::from_utf8_lossy(&ps.stdout).lines() {
            if let Some((pid, command)) = line.trim_start().split_once(' ')
                && command.contains(&caffeinate)
            {
                let _ = Command::new("kill").arg(pid).status();
            }
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn stub(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join(name)
}

fn alive(pid: u32) -> bool {
    Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

#[test]
fn a_working_agent_starts_one_holder_tied_to_the_server() {
    let f = Fixture::new("start");
    f.agents(&["idle", "working"]);

    let run = f.sync();

    assert!(run.status.success(), "stderr: {}", run.stderr);
    let starts = f.wait_for_starts(1);
    assert_eq!(starts.len(), 1, "stdout: {}", run.stdout);
    // herdr starts hooks itself, so the hook's parent is the herdr server.
    assert_eq!(starts[0].1, format!("-i -w {}", std::process::id()));
    assert_eq!(f.holders(), vec![starts[0].0]);
}

#[test]
fn a_hook_whose_server_is_gone_holds_nothing() {
    let f = Fixture::new("orphan");
    f.agents(&["working"]);
    let stderr = f.dir.join("stderr");

    // The shell exits at once, so the hook is left to launchd (pid 1), as when
    // the herdr server dies mid-hook. `caffeinate -w 1` would never end.
    let status = f
        .command("sh")
        .args(["-c", r#""$0" sync >/dev/null 2>"$1" & exit 0"#, BIN])
        .arg(&stderr)
        .status()
        .unwrap();
    assert!(status.success());

    let deadline = Instant::now() + Duration::from_secs(5);
    let message = loop {
        let message = std::fs::read_to_string(&stderr).unwrap_or_default();
        if !message.is_empty() || Instant::now() > deadline {
            break message;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(
        message.contains("herdr server is gone"),
        "stderr: {message}"
    );
    assert_eq!(f.starts_after_grace(), Vec::new());
}

#[test]
fn more_events_while_agents_work_keep_the_same_holder() {
    let f = Fixture::new("keep");
    f.agents(&["working"]);
    f.sync();
    let first = f.wait_for_starts(1);

    f.agents(&["working", "working"]);
    f.sync();
    f.sync();

    assert_eq!(f.starts_after_grace(), first);
    assert_eq!(f.holders(), vec![first[0].0]);
}

#[test]
fn hooks_fired_together_start_one_holder() {
    let f = Fixture::new("burst");
    f.agents(&["working", "working", "working"]);

    // herdr runs each hook on its own thread: a burst of status changes
    // starts several syncs at once.
    std::thread::scope(|scope| {
        let runs = (0..8).map(|_| scope.spawn(|| f.sync())).collect::<Vec<_>>();
        for run in runs {
            let run = run.join().unwrap();
            assert!(run.status.success(), "stderr: {}", run.stderr);
        }
    });

    let starts = f.starts_after_grace();
    assert_eq!(starts.len(), 1, "{starts:?}");
    assert_eq!(f.holders(), vec![starts[0].0]);
}

#[test]
fn another_servers_holder_is_left_alone() {
    let f = Fixture::new("other-server");
    // A named session runs its own server, and its hooks hold for it.
    let mut other = Command::new(f.dir.join("caffeinate"))
        .args(["-i", "-w", "1"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    assert_eq!(f.wait_for_starts(1).len(), 1);

    f.agents(&["idle"]);
    let run = f.sync();

    assert!(run.status.success(), "stderr: {}", run.stderr);
    assert_eq!(f.starts_after_grace().len(), 1);
    assert_eq!(f.holders(), vec![other.id()]);
    other.kill().unwrap();
    other.wait().unwrap();
}

#[test]
fn a_failed_agent_list_leaves_the_holder_alone() {
    let f = Fixture::new("herdr-fails");
    f.agents(&["working"]);
    f.sync();
    let held = f.wait_for_starts(1);

    let run = f.run(&[("STUB_HERDR_FAIL", "1")]);

    assert!(!run.status.success());
    assert!(
        run.stderr.contains("could not connect to the server"),
        "stderr: {}",
        run.stderr
    );
    assert_eq!(f.holders(), vec![held[0].0]);
}

#[test]
fn an_agent_list_without_agents_leaves_the_holder_alone() {
    let f = Fixture::new("no-agents");
    f.agents(&["working"]);
    f.sync();
    let held = f.wait_for_starts(1);

    std::fs::write(
        f.dir.join("agents.json"),
        r#"{"id":"cli:agent:list","error":{"code":"server_busy","message":"busy"}}"#,
    )
    .unwrap();
    let run = f.sync();

    assert!(!run.status.success(), "stdout: {}", run.stdout);
    assert_eq!(f.holders(), vec![held[0].0]);
}

#[test]
fn the_holder_goes_once_no_agent_is_working() {
    let f = Fixture::new("release");
    f.agents(&["working"]);
    f.sync();
    assert_eq!(f.wait_for_starts(1).len(), 1);

    f.agents(&["idle", "blocked", "done"]);
    let run = f.sync();

    assert!(run.status.success(), "stderr: {}", run.stderr);
    assert_eq!(f.wait_for_no_holders(), Vec::<u32>::new());
}
