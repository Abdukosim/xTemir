//! The Zabbix reader: asks the Zabbix API (JSON-RPC over HTTP) for the last
//! values of the items of one host. Uses the system `curl`, like the update
//! check; the token is handed over on stdin, never on a command line.

use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::{Value, json};

use super::collect::{Box_, Mount, MountKind, Snapshot, lock, publish};

#[derive(Clone, PartialEq)]
pub struct Config {
    pub url: String,
    pub token: String,
    pub insecure: bool,
}

/// Quotes a value for a curl config file.
fn quoted(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The URL of `api_jsonrpc.php` from what the user typed.
pub fn endpoint(url: &str) -> Option<String> {
    let u = url.trim().trim_end_matches('/');
    if !(u.starts_with("https://") || u.starts_with("http://")) || u.contains(['"', ' ', '\n']) {
        return None;
    }
    Some(if u.ends_with(".php") {
        u.to_string()
    } else {
        format!("{u}/api_jsonrpc.php")
    })
}

fn call(cfg: &Config, method: &str, params: Value) -> Result<Value, String> {
    let url = endpoint(&cfg.url).ok_or("Zabbix URL must start with http:// or https://")?;
    let body = json!({"jsonrpc":"2.0","method":method,"params":params,"id":1}).to_string();
    let mut conf = format!(
        "url = {}\nheader = \"Content-Type: application/json-rpc\"\nheader = {}\ndata-binary = {}\nsilent\nshow-error\nmax-time = 15\n",
        quoted(&url),
        quoted(&format!("Authorization: Bearer {}", cfg.token.trim())),
        quoted(&body),
    );
    if cfg.insecure {
        conf.push_str("insecure\n");
    }
    let mut command = Command::new("curl");
    command
        .args(["--config", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let mut child = command.spawn().map_err(|e| format!("curl: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(conf.as_bytes());
    }
    let out = child.wait_with_output().map_err(|e| format!("curl: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr)
            .trim()
            .chars()
            .take(200)
            .collect());
    }
    let v: Value = serde_json::from_slice(&out.stdout)
        .map_err(|_| "Zabbix did not answer with JSON".to_string())?;
    if let Some(e) = v.get("error") {
        let msg = e
            .get("data")
            .and_then(Value::as_str)
            .or_else(|| e.get("message").and_then(Value::as_str));
        return Err(format!("Zabbix: {}", msg.unwrap_or("error")));
    }
    v.get("result")
        .cloned()
        .ok_or_else(|| "Zabbix: empty answer".into())
}

/// Finds the host id by the session's name, its address or an interface with that address.
fn find_host(cfg: &Config, names: &[String]) -> Result<String, String> {
    let r = call(
        cfg,
        "host.get",
        json!({"output":["hostid"],"filter":{"host":names,"name":names},"searchByAny":true,"limit":1}),
    )?;
    if let Some(id) = r.get(0).and_then(|h| h["hostid"].as_str()) {
        return Ok(id.to_string());
    }
    for field in ["ip", "dns"] {
        let r = call(
            cfg,
            "hostinterface.get",
            json!({"output":["hostid"],"filter":{field:names},"limit":1}),
        )?;
        if let Some(id) = r.get(0).and_then(|h| h["hostid"].as_str()) {
            return Ok(id.to_string());
        }
    }
    Err(format!(
        "Zabbix has no host \"{}\"",
        names.first().cloned().unwrap_or_default()
    ))
}

fn val(items: &[(String, f64, String)], key: &str) -> Option<f64> {
    items.iter().find(|i| i.0 == key).map(|i| i.1)
}

/// Builds a reading from the last values of a host's items.
pub fn snapshot(items: &[(String, f64, String)]) -> Snapshot {
    let mut s = Snapshot::default();
    s.cpu = val(items, "system.cpu.util")
        .or_else(|| val(items, "system.cpu.util[,idle]").map(|i| 100.0 - i))
        .map(|v| v as f32);
    s.cpus = val(items, "system.cpu.num").map(|v| v as u32);
    let total = val(items, "vm.memory.size[total]");
    let avail = val(items, "vm.memory.size[available]");
    let pavail = val(items, "vm.memory.size[pavailable]");
    if let Some(t) = total {
        let used = match (avail, pavail) {
            (Some(a), _) => t - a,
            (None, Some(p)) => t * (1.0 - p / 100.0),
            _ => 0.0,
        };
        if avail.is_some() || pavail.is_some() {
            s.mem = Some((used.max(0.0) as u64, t as u64));
        }
    }
    let st = val(items, "system.swap.size[,total]");
    let sf = val(items, "system.swap.size[,free]");
    if let (Some(t), Some(f)) = (st, sf)
        && t > 0.0
    {
        s.swap = Some(((t - f).max(0.0) as u64, t as u64));
    }
    for (key, _, _) in items {
        let Some(rest) = key.strip_prefix("vfs.fs.size[") else {
            continue;
        };
        let Some((path, mode)) = rest.trim_end_matches(']').split_once(',') else {
            continue;
        };
        if mode != "total"
            || path.starts_with("/proc")
            || path.starts_with("/sys")
            || path.starts_with("/dev")
        {
            continue;
        }
        let total = val(items, key).unwrap_or(0.0);
        let used = val(items, &format!("vfs.fs.size[{path},used]")).or_else(|| {
            val(items, &format!("vfs.fs.size[{path},pused]")).map(|p| total * p / 100.0)
        });
        if let Some(used) = used
            && total > 0.0
        {
            s.mounts.push(Mount {
                path: path.to_string(),
                kind: MountKind::Local,
                used: used as u64,
                total: total as u64,
                fs: String::new(),
                slow: false,
            });
        }
    }
    let (mut rx, mut tx, mut any) = (0.0, 0.0, false);
    for (key, v, _) in items {
        let iface = |p: &str| {
            key.strip_prefix(p)
                .map(|r| r.trim_end_matches(']').to_string())
        };
        if let Some(i) = iface("net.if.in[").filter(|i| !i.starts_with("lo")) {
            let _ = i;
            rx += v / 8.0;
            any = true;
        } else if let Some(i) = iface("net.if.out[").filter(|i| !i.starts_with("lo")) {
            let _ = i;
            tx += v / 8.0;
            any = true;
        }
    }
    if any {
        s.net = Some((rx, tx));
    }
    s.temp = items
        .iter()
        .filter(|(k, v, u)| {
            (k.contains("temp") || k.contains("thermal"))
                && (u.contains('C') || u.is_empty())
                && *v > 0.0
                && *v < 150.0
        })
        .map(|i| i.1 as f32)
        .fold(None, |m: Option<f32>, v| Some(m.map_or(v, |m| m.max(v))));
    s.load = val(items, "system.cpu.load[all,avg1]")
        .or_else(|| val(items, "system.cpu.load[percpu,avg1]"))
        .map(|a| {
            let g = |k: &str| val(items, k).unwrap_or(a) as f32;
            [
                a as f32,
                g("system.cpu.load[all,avg5]"),
                g("system.cpu.load[all,avg15]"),
            ]
        });
    s.uptime = val(items, "system.uptime").map(|v| v as u64);
    s
}

fn poll(cfg: &Config, names: &[String], host: &mut Option<String>) -> Result<Snapshot, String> {
    let id = match host {
        Some(id) => id.clone(),
        None => {
            let id = find_host(cfg, names)?;
            *host = Some(id.clone());
            id
        }
    };
    let r = call(
        cfg,
        "item.get",
        json!({"output":["key_","lastvalue","units"],"hostids":id,"filter":{"status":0,"state":0},"limit":4000}),
    )?;
    let items: Vec<(String, f64, String)> = r
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|i| {
                    Some((
                        i["key_"].as_str()?.to_string(),
                        i["lastvalue"].as_str()?.parse().ok()?,
                        i["units"].as_str().unwrap_or("").to_string(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    if items.is_empty() {
        *host = None;
        return Err("Zabbix has no numeric items for this host".into());
    }
    Ok(snapshot(&items))
}

/// Polls in the background until `stop` is set. Zabbix itself collects every
/// minute or so, so it is not asked more often than every 5 seconds.
pub fn start(
    cfg: Config,
    names: Vec<String>,
    interval: u32,
    shared: Box_,
    stop: Arc<AtomicBool>,
    keep: usize,
    ctx: eframe::egui::Context,
) {
    std::thread::spawn(move || {
        let mut host = None;
        while !stop.load(Ordering::Relaxed) {
            match poll(&cfg, &names, &mut host) {
                Ok(snap) => publish(&shared, snap, keep),
                Err(e) => lock(&shared).error = Some(e),
            }
            ctx.request_repaint();
            let mut waited = 0;
            while waited < interval.max(5) * 10 && !stop.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(100));
                waited += 1;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoint_is_completed_and_checked() {
        assert_eq!(
            endpoint("https://z.example/zabbix/").unwrap(),
            "https://z.example/zabbix/api_jsonrpc.php"
        );
        assert_eq!(
            endpoint("http://z/api_jsonrpc.php").unwrap(),
            "http://z/api_jsonrpc.php"
        );
        assert!(endpoint("ftp://z").is_none());
        assert!(endpoint("https://z\"x").is_none());
    }

    #[test]
    fn config_values_are_escaped() {
        assert_eq!(quoted("a\"b\\c\n"), "\"a\\\"b\\\\c\\n\"");
    }

    #[test]
    fn items_become_a_reading() {
        let it = |k: &str, v: f64| (k.to_string(), v, String::new());
        let items = vec![
            it("system.cpu.util", 42.0),
            it("vm.memory.size[total]", 1000.0),
            it("vm.memory.size[available]", 400.0),
            it("vfs.fs.size[/,total]", 500.0),
            it("vfs.fs.size[/,used]", 200.0),
            it("net.if.in[eth0]", 8000.0),
            it("net.if.out[eth0]", 16000.0),
            it("net.if.in[lo]", 999999.0),
            it("system.cpu.load[all,avg1]", 0.5),
            it("system.uptime", 90.0),
        ];
        let s = snapshot(&items);
        assert_eq!(s.cpu, Some(42.0));
        assert_eq!(s.mem, Some((600, 1000)));
        assert_eq!(s.main_disk().unwrap().used, 200);
        assert_eq!(s.net, Some((1000.0, 2000.0)));
        assert_eq!(s.load.unwrap()[0], 0.5);
    }
}
