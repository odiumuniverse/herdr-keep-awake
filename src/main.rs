use std::os::unix::process::CommandExt;
use std::process::{Command, ExitCode, Stdio};

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        Some("sync") => match sync() {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("keep-awake: {err}");
                ExitCode::FAILURE
            }
        },
        _ => {
            eprintln!("usage: herdr-keep-awake sync");
            ExitCode::from(2)
        }
    }
}

fn sync() -> Result<(), String> {
    // herdr runs the hooks of a burst at once. The lock makes them take
    // turns, so each one sees the holder the previous one started.
    let state = std::env::var_os("HERDR_PLUGIN_STATE_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let lock = std::fs::File::create(state.join("sync.lock"))
        .map_err(|err| format!("could not open the lock in {}: {err}", state.display()))?;
    lock.lock()
        .map_err(|err| format!("could not take the lock: {err}"))?;

    let working = working_agents()?;
    let caffeinate = std::env::var("HERDR_KEEP_AWAKE_CAFFEINATE")
        .unwrap_or_else(|_| "/usr/bin/caffeinate".to_string());
    // herdr starts every hook itself, so the parent is the herdr server. A
    // hook outliving it is left to launchd, and `caffeinate -w 1` never ends.
    let server = std::os::unix::process::parent_id();
    if server == 1 {
        return Err("the herdr server is gone".to_string());
    }
    let held = holders(&caffeinate, server)?;
    // stdout lands in `herdr plugin log`.
    match (working.is_empty(), held.as_slice()) {
        (true, []) => println!("no agent is working"),
        (true, held) => {
            release(held)?;
            println!("no agent is working: stopped holder {held:?}");
        }
        (false, []) => {
            let pid = spawn_holder(&caffeinate, server)?;
            println!("working: {}: started holder {pid}", working.join(", "));
        }
        (false, held) => println!("working: {}: holder {held:?}", working.join(", ")),
    }
    Ok(())
}

/// The agents herdr reports as working, as "<agent> <pane>". A failed call
/// or an answer without an agent list is an error, never "nobody works":
/// that would let the Mac sleep under a running agent.
fn working_agents() -> Result<Vec<String>, String> {
    let herdr = std::env::var("HERDR_BIN_PATH").unwrap_or_else(|_| "herdr".to_string());
    let output = Command::new(&herdr)
        .args(["agent", "list"])
        .stdin(Stdio::null())
        .output()
        .map_err(|err| format!("could not run {herdr}: {err}"))?;
    if !output.status.success() {
        return Err(format!(
            "herdr agent list failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let list: serde_json::Value =
        serde_json::from_slice(&output.stdout).map_err(|err| format!("herdr agent list: {err}"))?;
    let agents = list["result"]["agents"].as_array().ok_or_else(|| {
        format!(
            "herdr agent list answered without agents: {}",
            String::from_utf8_lossy(&output.stdout).trim()
        )
    })?;
    Ok(agents
        .iter()
        .filter(|agent| agent["agent_status"] == "working")
        .map(|agent| {
            let name = agent["agent"].as_str().unwrap_or("agent");
            let pane = agent["pane_id"].as_str().unwrap_or("?");
            format!("{name} {pane}")
        })
        .collect())
}

/// Pids of the caffeinates held for this server: their command line ends
/// with `<caffeinate> -i -w <server pid>`.
fn holders(caffeinate: &str, server: u32) -> Result<Vec<u32>, String> {
    let output = Command::new("/bin/ps")
        .args(["-axo", "pid=,command="])
        .stdin(Stdio::null())
        .output()
        .map_err(|err| format!("could not run ps: {err}"))?;
    let tail = format!("{caffeinate} -i -w {server}");
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let (pid, command) = line.trim_start().split_once(' ')?;
            if command.trim_end().ends_with(&tail) {
                pid.parse().ok()
            } else {
                None
            }
        })
        .collect())
}

fn release(pids: &[u32]) -> Result<(), String> {
    if pids.is_empty() {
        return Ok(());
    }
    Command::new("/bin/kill")
        .arg("-TERM")
        .args(pids.iter().map(u32::to_string))
        .stdin(Stdio::null())
        .status()
        .map_err(|err| format!("could not run kill: {err}"))?;
    Ok(())
}

/// Starts `caffeinate -i -w <server>`: it keeps the system from idle sleep
/// (the screen still sleeps) and exits on its own when the server does. It
/// gets its own process group and no pipes, so the hook ends now and herdr
/// does not wait for the holder's output.
fn spawn_holder(caffeinate: &str, server: u32) -> Result<u32, String> {
    let child = Command::new(caffeinate)
        .args(["-i", "-w", &server.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|err| format!("could not start {caffeinate}: {err}"))?;
    Ok(child.id())
}
