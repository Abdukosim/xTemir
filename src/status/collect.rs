//! Reads the state of a server: what the data looks like, how the SSH reader
//! turns the output of a small shell loop into it, and the shared box the
//! banner reads from.

use eframe::egui;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::config::Session;
use crate::offer::Offer;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MountKind {
    Local,
    Network,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Mount {
    pub path: String,
    pub kind: MountKind,
    pub used: u64,
    pub total: u64,
    /// The file system type (`ext4`, `nfs4`, ...); empty when not known.
    pub fs: String,
    /// A network mount that did not answer in time.
    pub slow: bool,
}

impl Mount {
    pub fn pct(&self) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            (self.used as f64 * 100.0 / self.total as f64) as f32
        }
    }
}

/// One reading of a server. Everything is optional: a server may not have it.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Snapshot {
    pub cpu: Option<f32>,
    /// Load of every core, in percent (empty when the server does not tell).
    pub cores: Vec<f32>,
    pub cpus: Option<u32>,
    pub mem: Option<(u64, u64)>,
    pub swap: Option<(u64, u64)>,
    pub mounts: Vec<Mount>,
    /// Bytes per second in and out.
    pub net: Option<(f64, f64)>,
    pub temp: Option<f32>,
    pub load: Option<[f32; 3]>,
    pub uptime: Option<u64>,
    pub custom: Vec<(String, String)>,
    /// The system the server reported (`linux`, `openbsd`, ...).
    pub os: Option<String>,
    /// `uname -s` of a system the panel cannot read.
    pub unsupported: Option<String>,
}

impl Snapshot {
    /// Every local disk, fullest first. A mount of the same disk at another
    /// path (a bind mount) is listed once.
    pub fn disks(&self) -> Vec<&Mount> {
        let mut out: Vec<&Mount> = Vec::new();
        for m in &self.mounts {
            if m.kind == MountKind::Local
                && m.total > 0
                && !out
                    .iter()
                    .any(|o| o.total == m.total && o.used == m.used && o.fs == m.fs)
            {
                out.push(m);
            }
        }
        out.sort_by(|a, b| b.pct().total_cmp(&a.pct()));
        out
    }

    /// The disk the banner shows as "Disk": the root, else the biggest local one.
    pub fn main_disk(&self) -> Option<&Mount> {
        self.mounts
            .iter()
            .find(|m| m.path == "/" && m.kind == MountKind::Local && m.total > 0)
            .or_else(|| {
                self.mounts
                    .iter()
                    .filter(|m| m.kind == MountKind::Local && m.total > 0)
                    .max_by_key(|m| m.total)
            })
    }
}

/// What the readers write and the banner reads.
#[derive(Default)]
pub struct Shared {
    pub snap: Option<Snapshot>,
    pub cpu_hist: VecDeque<f32>,
    pub mem_hist: VecDeque<f32>,
    pub rx_hist: VecDeque<f32>,
    pub tx_hist: VecDeque<f32>,
    pub error: Option<String>,
    /// The reader stopped by itself (connection lost).
    pub ended: bool,
    pub updated: Option<Instant>,
}

pub type Box_ = Arc<Mutex<Shared>>;

pub fn lock(b: &Box_) -> std::sync::MutexGuard<'_, Shared> {
    b.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn push(h: &mut VecDeque<f32>, v: f32, keep: usize) {
    h.push_back(v);
    while h.len() > keep.max(10) {
        h.pop_front();
    }
}

/// Stores a new reading and the history points that come from it.
pub fn publish(b: &Box_, snap: Snapshot, keep: usize) {
    let mut s = lock(b);
    if let Some(c) = snap.cpu {
        push(&mut s.cpu_hist, c, keep);
    }
    if let Some((u, t)) = snap.mem {
        push(&mut s.mem_hist, u as f32 * 100.0 / t.max(1) as f32, keep);
    }
    if let Some((rx, tx)) = snap.net {
        push(&mut s.rx_hist, rx as f32, keep);
        push(&mut s.tx_hist, tx as f32, keep);
    }
    s.snap = Some(snap);
    s.error = None;
    s.updated = Some(Instant::now());
}

// ---- the remote script -----------------------------------------------------

/// Single-quotes a value for `sh`.
fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// The systems the Status panel can read: key, name, what it runs. The key
/// is what a session stores in `os_type` (empty = detect with `uname -s`).
pub const OS_TYPES: &[(&str, &str, &str)] = &[
    (
        "linux",
        "Linux",
        "Linux: /proc (stat, meminfo, loadavg, net/dev, mounts), stat -f",
    ),
    (
        "openbsd",
        "OpenBSD",
        "OpenBSD: sysctl (kern.cp_time, hw.ncpu, hw.physmem, vm.loadavg, kern.boottime, hw.sensors), vmstat -s, swapctl, netstat -ib, mount, df -k",
    ),
    (
        "freebsd",
        "FreeBSD",
        "FreeBSD: sysctl (kern.cp_time(s), hw.ncpu, hw.physmem, vm.stats, vm.loadavg, kern.boottime), swapinfo, netstat -ib, mount, df -k",
    ),
    (
        "netbsd",
        "NetBSD",
        "NetBSD: sysctl (kern.cp_time, hw.ncpu, hw.physmem64, vm.loadavg, kern.boottime), vmstat -s, swapctl, netstat -ib, mount, df -k",
    ),
    (
        "macos",
        "macOS",
        "macOS: sysctl (hw.ncpu, hw.memsize, vm.loadavg, vm.swapusage, kern.boottime), top -l, vm_stat, netstat -ib, mount, df -k",
    ),
    (
        "other",
        "Other",
        "Other: the Status panel cannot read this system and shows a message instead",
    ),
];

/// What the Status panel runs for a system, as a short note for the host
/// settings (the English text is the key of the language files).
pub fn os_hint(key: &str) -> &'static str {
    if key.is_empty() {
        return "Auto: uname -s decides on connecting. Linux: /proc and df; OpenBSD, FreeBSD, NetBSD, macOS: sysctl, vmstat/top, netstat -ib, df -k";
    }
    OS_TYPES
        .iter()
        .find(|(k, _, _)| *k == key)
        .map_or("", |(_, _, h)| *h)
}

/// The loop that runs on the server. It only reads; the numbers are worked
/// out here. Every network mount is read with a time limit (`timeout 2`, or a
/// watched background job where there is no `timeout`), so a dead NFS server
/// cannot freeze it. `os` is a key of `OS_TYPES`, or empty to detect it.
pub fn script(interval: u32, custom: &[String], virtual_disks: bool, os: &str) -> String {
    // Memory-only and kernel file systems are hidden unless asked for.
    let (skip_fs, skip_path, bsd_skip) = if virtual_disks {
        (
            "proc|sysfs|devpts|cgroup2?|autofs|mqueue|hugetlbfs|debugfs|tracefs|securityfs|pstore|bpf|configfs|fusectl|binfmt_misc|nsfs|efivarfs|rpc_pipefs|nfsd",
            "proc|sys",
            "devfs|fdescfs|procfs|linprocfs|linsysfs|kernfs|ptyfs|autofs|devfd|map",
        )
    } else {
        (
            "proc|sysfs|tmpfs|devtmpfs|devpts|cgroup2?|overlay|squashfs|autofs|mqueue|hugetlbfs|debugfs|tracefs|securityfs|pstore|bpf|configfs|fusectl|binfmt_misc|ramfs|nsfs|efivarfs|rpc_pipefs|nfsd",
            "proc|sys|dev|run|snap",
            "devfs|fdescfs|procfs|linprocfs|linsysfs|kernfs|ptyfs|autofs|devfd|map|tmpfs|mfs|nullfs|unionfs",
        )
    };
    let os: String = os.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    let mut s = String::from(
        r#"T=""; command -v timeout >/dev/null 2>&1 && T="timeout 2"
"#,
    );
    for (i, c) in custom.iter().enumerate() {
        s.push_str(&format!("C{i}={}\n", sh_quote(c)));
    }
    s.push_str(
        &SCRIPT_BODY
            .replace("@OS@", &os)
            .replace("@SKIPFS@", skip_fs)
            .replace("@SKIPPATH@", skip_path)
            .replace("@BSDSKIP@", bsd_skip),
    );
    s.push_str("xt_sample() {\necho \"@@B\"\necho \"os=$XT_OS\"\nxt_$XT_OS\n");
    for i in 0..custom.len() {
        s.push_str(&format!(
            "echo \"c{i}=$( (eval \"$C{i}\") </dev/null 2>&1 | head -n1 | cut -c1-200)\"\n"
        ));
    }
    s.push_str(&format!(
        "echo \"@@E\"\n}}\nxt_sample\nsleep 1\nwhile :; do\nxt_sample\nsleep {interval}\ndone\n"
    ));
    s
}

/// The shell functions, one reader per system. Each prints `key=value` lines
/// in the shape `parse_block` knows: the Linux `/proc` numbers where the
/// system has them, else the same figures worked out from `sysctl` and friends.
const SCRIPT_BODY: &str = r#"XT_OS="@OS@"
if [ -z "$XT_OS" ]; then
  case "$(uname -s 2>/dev/null)" in
    Linux) XT_OS=linux;; OpenBSD) XT_OS=openbsd;; FreeBSD) XT_OS=freebsd;;
    NetBSD) XT_OS=netbsd;; Darwin) XT_OS=macos;; *) XT_OS=other;;
  esac
fi
case "$XT_OS" in
  linux|openbsd|freebsd|netbsd|macos) ;;
  *) printf '@@B\nunsupported=%s\n@@E\n' "$(uname -s 2>/dev/null)"; exit 0;;
esac
xt_to() {
  if [ -n "$T" ]; then $T "$@" 2>/dev/null; return; fi
  f=$(mktemp /tmp/xt.XXXXXX 2>/dev/null) || return 1
  "$@" >"$f" 2>/dev/null & p=$!
  n=0
  while kill -0 $p 2>/dev/null; do
    n=$((n+1))
    if [ $n -gt 20 ]; then kill -9 $p 2>/dev/null; rm -f "$f"; return 1; fi
    sleep 0.1
  done
  wait $p; rc=$?; cat "$f"; rm -f "$f"; return $rc
}
xt_linux() {
echo "cpu=$(head -n1 /proc/stat)"
grep '^cpu[0-9]' /proc/stat | sed 's/^cpu\([0-9]*\) /core\1=/'
echo "up=$(cut -d' ' -f1 /proc/uptime)"
echo "load=$(cut -d' ' -f1-3 /proc/loadavg)"
echo "ncpu=$(grep -c '^processor' /proc/cpuinfo)"
awk '/^(MemTotal|MemAvailable|SwapTotal|SwapFree):/{gsub(":","",$1);printf "%s=%s\n",$1,$2}' /proc/meminfo
awk 'NR>2{gsub(":"," ");if($1!="lo"){r+=$2;t+=$10}}END{print "net="r+0" "t+0}' /proc/net/dev
for f in /sys/class/thermal/thermal_zone*/temp /sys/class/hwmon/hwmon*/temp*_input; do [ -r "$f" ] && { read v < "$f"; echo "$v"; }; done 2>/dev/null | sort -n | tail -n1 | sed 's/^/temp=/'
awk '$3!~/^(@SKIPFS@)$/ && $2!~/^\/(@SKIPPATH@)/ {print $2" "$3}' /proc/mounts | head -n 60 | while read mp fs; do
  mp=$(printf '%b' "$mp")
  case "$fs" in nfs*|cifs|smb*|*sshfs|ceph|*glusterfs|9p|afs|lustre|davfs|fuse.rclone) k=n;; *) k=l;; esac
  out=$($T stat -f -c '%S %b %f' "$mp" 2>/dev/null); rc=$?
  if [ $rc -eq 0 ]; then echo "mnt=$k|$mp|$fs|$out"; else echo "mnt=$k|$mp|$fs|slow"; fi
done
}
xt_bsd_common() {
echo "clock=$(date +%s)"
b=$(sysctl -n kern.boottime 2>/dev/null)
case "$b" in *sec*) b=$(echo "$b" | sed 's/^[^s]*sec = \([0-9]*\).*/\1/');; *[!0-9]*) b="";; esac
[ -n "$b" ] && echo "up=$(( $(date +%s) - b ))"
echo "load=$(sysctl -n vm.loadavg 2>/dev/null | tr -d '{}' | awk '{print $1,$2,$3}')"
echo "ncpu=$(sysctl -n hw.ncpu 2>/dev/null)"
netstat -ibn 2>/dev/null | awk 'NR==1{for(i=1;i<=NF;i++){if($i=="Ibytes")a=NF-i;if($i=="Obytes")b=NF-i}next} $3~/^<Link/ && $1!~/^(lo|pflog|enc|pfsync)/ {r+=$(NF-a);t+=$(NF-b)}END{print "net="r+0" "t+0}'
mount 2>/dev/null | awk '{
  a=index($0," on "); if(a==0)next
  if((b=index($0," type "))>0){mp=substr($0,a+4,b-a-4);split(substr($0,b+6),w," ");fs=w[1]}
  else{rest=substr($0,a+4);b=index(rest," (");mp=substr(rest,1,b-1);fs=substr(rest,b+2);sub(/[,)].*/,"",fs)}
  if(fs ~ /^(@BSDSKIP@)$/ || mp ~ /^\/(System\/Volumes\/(VM|Preboot|Update|xarts|iSCPreboot|Hardware)|private\/var\/vm|dev|proc)/)next
  print mp"|"fs}' | head -n 60 | while IFS='|' read -r mp fs; do
  case "$fs" in nfs*|smbfs|cifs|afpfs|webdav|*sshfs|fusefs|portal) k=n;; *) k=l;; esac
  if [ $k = n ]; then out=$(xt_to df -kP "$mp"); else out=$(df -kP "$mp" 2>/dev/null); fi
  v=$(echo "$out" | tail -n 1 | awk '{for(i=1;i<=NF;i++)if($i~/%$/){print 1024, $(i-3), $(i-3)-$(i-2);exit}}')
  if [ -n "$v" ]; then echo "mnt=$k|$mp|$fs|$v"; else echo "mnt=$k|$mp|$fs|slow"; fi
done
}
xt_cpu_times5() {
set -- $(sysctl -n kern.cp_time 2>/dev/null)
[ $# -ge 5 ] && echo "cpu=cpu  $1 $2 $3 $5 0 0 $4"
}
xt_freebsd() {
xt_bsd_common
xt_cpu_times5
set -- $(sysctl -n kern.cp_times 2>/dev/null); i=0
while [ $# -ge 5 ]; do echo "core$i=$1 $2 $3 $5 0 0 $4"; shift 5; i=$((i+1)); done
ps=$(sysctl -n hw.pagesize 2>/dev/null); t=$(sysctl -n hw.physmem 2>/dev/null)
f=$(sysctl -n vm.stats.vm.v_free_count vm.stats.vm.v_inactive_count vm.stats.vm.v_cache_count 2>/dev/null | awk '{s+=$1}END{print s+0}')
[ -n "$t" ] && echo "MemTotal=$((t/1024))" && echo "MemAvailable=$((f*ps/1024))"
swapinfo -k 2>/dev/null | awk '$1!="Device" && $1!="Total"{t+=$2;u+=$3}END{if(t>0){print "SwapTotal="t;print "SwapFree="t-u}}'
echo "temp=$(sysctl -n dev.cpu.0.temperature 2>/dev/null | awk '{print $1+0}')"
}
xt_bsd_vmstat() {
t=$(sysctl -n hw.physmem64 2>/dev/null || sysctl -n hw.physmem 2>/dev/null)
eval "$(vmstat -s 2>/dev/null | awk '/bytes per page/{p=$1} /pages free/{f=$1} /pages inactive/{i=$1} END{print "ps="p+0" pf="f+0" pi="i+0}')"
[ -n "$t" ] && echo "MemTotal=$((t/1024))" && echo "MemAvailable=$(( (pf+pi)*ps/1024 ))"
swapctl -s -k 2>/dev/null | awk '/^total:/{print "SwapTotal="$2;print "SwapFree="$2-$5}'
}
xt_netbsd() {
xt_bsd_common
xt_cpu_times5
xt_bsd_vmstat
}
xt_openbsd() {
xt_bsd_common
set -- $(sysctl -n kern.cp_time 2>/dev/null | tr ',' ' ')
[ $# -ge 6 ] && echo "cpu=cpu  $1 $2 $3 $6 0 0 $4 $5"
xt_bsd_vmstat
for s in hw.sensors.cpu0.temp0 hw.sensors.acpitz0.temp0; do
  v=$(sysctl -n $s 2>/dev/null | awk '{print $1+0}'); [ -n "$v" ] && { echo "temp=$v"; break; }
done
}
xt_macos() {
xt_bsd_common
top -l 2 -n 0 -s 1 2>/dev/null | awk '/^CPU usage/{l=$0} END{if(match(l,/[0-9.]+% idle/)){print "cpupct="100-substr(l,RSTART,RLENGTH-6)}}'
t=$(sysctl -n hw.memsize 2>/dev/null)
[ -n "$t" ] && echo "MemTotal=$((t/1024))"
vm_stat 2>/dev/null | awk '/page size of/{ps=$8} /^Pages free/{f=$3+0} /^Pages inactive/{i=$3+0} /^Pages speculative/{s=$3+0} END{printf "MemAvailable=%d\n",(f+i+s)*ps/1024}'
sysctl -n vm.swapusage 2>/dev/null | awk 'function k(x){v=x+0;if(x~/G/)v*=1048576;else if(x~/M/)v*=1024;else if(x~/K/)v=v;else v/=1024;return int(v)} {t=k($3);u=k($6);if(t>0){print "SwapTotal="t;print "SwapFree="t-u}}'
}
"#;

// ---- parsing ---------------------------------------------------------------

/// What is kept between two readings to work out rates.
#[derive(Default, Clone)]
pub struct Prev {
    cpu: Option<(u64, u64)>,
    cores: Vec<Option<(u64, u64)>>,
    net: Option<(u64, u64, f64)>,
}

fn num<T: std::str::FromStr>(s: &str) -> Option<T> {
    s.trim().parse().ok()
}

/// Turns the lines between `@@B` and `@@E` into a reading.
pub fn parse_block(lines: &[String], labels: &[String], prev: &mut Prev) -> Snapshot {
    let mut snap = Snapshot::default();
    let mut up_secs: Option<f64> = None;
    let mut clock: Option<f64> = None;
    let mut core_seen = false;
    let (mut mem_total, mut mem_avail, mut sw_total, mut sw_free) = (None, None, None, None);
    let mut net_now: Option<(u64, u64)> = None;
    for line in lines {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        match k {
            "cpu" => {
                let f: Vec<u64> = v.split_whitespace().skip(1).filter_map(num).collect();
                if f.len() >= 4 {
                    let total: u64 = f.iter().take(8).sum();
                    let idle = f[3] + f.get(4).copied().unwrap_or(0);
                    if let Some((pt, pi)) = prev.cpu
                        && total > pt
                    {
                        let busy = (total - pt).saturating_sub(idle.saturating_sub(pi));
                        snap.cpu = Some((busy as f64 * 100.0 / (total - pt) as f64) as f32);
                    }
                    prev.cpu = Some((total, idle));
                }
            }
            _ if k.starts_with("core")
                && k[4..].chars().all(|c| c.is_ascii_digit())
                && k.len() > 4 =>
            {
                let Ok(i) = k[4..].parse::<usize>() else {
                    continue;
                };
                if i >= 512 {
                    continue;
                }
                let f: Vec<u64> = v.split_whitespace().filter_map(num).collect();
                if f.len() >= 4 {
                    let total: u64 = f.iter().take(8).sum();
                    let idle = f[3] + f.get(4).copied().unwrap_or(0);
                    if prev.cores.len() <= i {
                        prev.cores.resize(i + 1, None);
                    }
                    if snap.cores.len() <= i {
                        snap.cores.resize(i + 1, 0.0);
                    }
                    if let Some((pt, pi)) = prev.cores[i]
                        && total > pt
                    {
                        let busy = (total - pt).saturating_sub(idle.saturating_sub(pi));
                        snap.cores[i] = (busy as f64 * 100.0 / (total - pt) as f64) as f32;
                        core_seen = true;
                    }
                    prev.cores[i] = Some((total, idle));
                }
            }
            "os" => snap.os = Some(v.trim().to_string()).filter(|o| !o.is_empty()),
            "unsupported" => snap.unsupported = Some(v.trim().to_string()),
            "clock" => clock = num::<f64>(v),
            "cpupct" => snap.cpu = num::<f32>(v).map(|p| p.clamp(0.0, 100.0)),
            "up" => {
                up_secs = num::<f64>(v);
                snap.uptime = up_secs.map(|u| u as u64);
            }
            "load" => {
                let f: Vec<f32> = v.split_whitespace().filter_map(num).collect();
                if f.len() == 3 {
                    snap.load = Some([f[0], f[1], f[2]]);
                }
            }
            "ncpu" => snap.cpus = num::<u32>(v).filter(|n| *n > 0),
            "MemTotal" => mem_total = num::<u64>(v.trim_end_matches("kB")),
            "MemAvailable" => mem_avail = num::<u64>(v.trim_end_matches("kB")),
            "SwapTotal" => sw_total = num::<u64>(v.trim_end_matches("kB")),
            "SwapFree" => sw_free = num::<u64>(v.trim_end_matches("kB")),
            "net" => {
                let f: Vec<u64> = v.split_whitespace().filter_map(num).collect();
                if f.len() == 2 {
                    net_now = Some((f[0], f[1]));
                }
            }
            "temp" => {
                // Millidegrees; some sensors report whole degrees.
                if let Some(t) = num::<f32>(v) {
                    let t = if t.abs() > 300.0 { t / 1000.0 } else { t };
                    if (-40.0..150.0).contains(&t) && t != 0.0 {
                        snap.temp = Some(t);
                    }
                }
            }
            "mnt" => {
                let mut p = v.splitn(4, '|');
                let (Some(kind), Some(path), Some(fs), Some(rest)) =
                    (p.next(), p.next(), p.next(), p.next())
                else {
                    continue;
                };
                let fs: String = fs.chars().take(24).collect();
                let kind = if kind == "n" {
                    MountKind::Network
                } else {
                    MountKind::Local
                };
                if rest == "slow" {
                    if kind == MountKind::Network {
                        snap.mounts.push(Mount {
                            path: path.chars().take(120).collect(),
                            kind,
                            used: 0,
                            total: 0,
                            fs: fs.clone(),
                            slow: true,
                        });
                    }
                    continue;
                }
                let f: Vec<u64> = rest.split_whitespace().filter_map(num).collect();
                if f.len() == 3 && f[1] > 0 {
                    let (bs, blocks, free) = (f[0], f[1], f[2]);
                    snap.mounts.push(Mount {
                        path: path.chars().take(120).collect(),
                        kind,
                        used: blocks.saturating_sub(free).saturating_mul(bs),
                        total: blocks.saturating_mul(bs),
                        fs: fs.clone(),
                        slow: false,
                    });
                }
            }
            _ if k.starts_with('c') && k[1..].chars().all(|c| c.is_ascii_digit()) => {
                if let Ok(i) = k[1..].parse::<usize>()
                    && let Some(label) = labels.get(i)
                {
                    snap.custom.push((label.clone(), v.trim().to_string()));
                }
            }
            _ => {}
        }
    }
    if !core_seen {
        // The first reading has no rates yet.
        snap.cores.clear();
    }
    if snap.cpu.is_none() && !snap.cores.is_empty() {
        // No total from the server: the mean of the cores.
        snap.cpu = Some(snap.cores.iter().sum::<f32>() / snap.cores.len() as f32);
    }
    if let (Some(t), Some(a)) = (mem_total, mem_avail) {
        snap.mem = Some((t.saturating_sub(a) * 1024, t * 1024));
    }
    if let (Some(t), Some(f)) = (sw_total, sw_free)
        && t > 0
    {
        snap.swap = Some((t.saturating_sub(f) * 1024, t * 1024));
    }
    if let (Some((rx, tx)), Some(now)) = (net_now, up_secs.or(clock)) {
        if let Some((prx, ptx, pt)) = prev.net
            && now > pt
            && rx >= prx
            && tx >= ptx
        {
            let dt = now - pt;
            snap.net = Some(((rx - prx) as f64 / dt, (tx - ptx) as f64 / dt));
        }
        prev.net = Some((rx, tx, now));
    }
    snap
}

/// The text for a system the panel cannot read, with its `uname -s`.
fn unsupported_message(sys: &str) -> String {
    let sys = if sys.is_empty() { "?" } else { sys };
    format!(
        "{} ({sys})",
        crate::lang::tr(
            "The Status panel does not support this system. Choose its OS type in the host's Advanced settings."
        )
    )
}

/// The reader ran but found nothing: the chosen system is probably wrong.
fn no_data_message(os: Option<&str>) -> String {
    let name = os
        .and_then(|k| OS_TYPES.iter().find(|(key, _, _)| *key == k))
        .map_or("?", |(_, n, _)| *n);
    format!(
        "{} ({name})",
        crate::lang::tr(
            "The server returned no data. Check the OS type in the host's Advanced settings."
        )
    )
}

/// Shown when a gateway did not run the status loop.
pub const GATEWAY_NO_EXEC: &str = "The gateway did not give a command channel to the server, so the status cannot be read through it.";

// ---- the SSH reader --------------------------------------------------------

/// A running reader: dropping it stops it.
pub struct Collector {
    pub shared: Box_,
    stop: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
    /// What it was started with; a different key means start again.
    pub key: String,
    /// The connection goes through a gateway: failures say so.
    pub gateway: bool,
    _offer: Option<Offer>,
}

impl Drop for Collector {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(mut c) = self.child.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

impl Collector {
    pub fn new(key: String, shared: Box_, offer: Option<Offer>) -> Self {
        Self {
            shared,
            stop: Arc::new(AtomicBool::new(false)),
            child: Arc::new(Mutex::new(None)),
            key,
            gateway: false,
            _offer: offer,
        }
    }

    /// Opens its own `ssh` connection (a second channel to the host, never
    /// the terminal's) and reads the loop's output on a thread.
    pub fn start_ssh(
        &mut self,
        session: &Session,
        envs: Vec<(String, String)>,
        interval: u32,
        custom: Vec<(String, String)>,
        keep: usize,
        virtual_disks: bool,
        ctx: egui::Context,
    ) {
        let mut args = match crate::ssh::args(session) {
            Ok(a) => a,
            Err(e) => {
                lock(&self.shared).error = Some(format!("{e:#}"));
                return;
            }
        };
        let host = args.pop().unwrap_or_default();
        args.pop(); // "--"
        let batch = envs.is_empty();
        args.retain(|a| a != "-t" && a != "-tt");
        for option in [
            "ClearAllForwardings=yes",
            "ForwardX11=no",
            "ConnectTimeout=15",
            "ServerAliveInterval=15",
            "ServerAliveCountMax=3",
        ] {
            args.extend(["-o".into(), option.into()]);
        }
        if batch {
            // No saved password to hand over: keys and the agent only.
            args.extend(["-o".into(), "BatchMode=yes".into()]);
        }
        args.extend(["-T".into(), "--".into(), host, "sh".into(), "-s".into()]);
        let labels: Vec<String> = custom.iter().map(|c| c.0.clone()).collect();
        let cmds: Vec<String> = custom.iter().map(|c| c.1.clone()).collect();
        let text = script(interval, &cmds, virtual_disks, &session.os_type);

        let mut command = Command::new("ssh");
        command
            .args(&args)
            .envs(envs)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        let mut child = match command.spawn() {
            Ok(c) => c,
            Err(e) => {
                lock(&self.shared).error = Some(format!("ssh: {e}"));
                return;
            }
        };
        let (stdin, stdout, stderr) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take());
        *self.child.lock().unwrap_or_else(|e| e.into_inner()) = Some(child);
        let shared = self.shared.clone();
        let stop = self.stop.clone();
        // The script goes in on stdin; stdin stays open so `sh` keeps running.
        let mut stdin = stdin;
        if let Some(w) = stdin.as_mut() {
            let _ = w.write_all(text.as_bytes());
            let _ = w.flush();
        }
        let err_shared = shared.clone();
        let gateway = self.gateway;
        if let Some(stderr) = stderr {
            std::thread::spawn(move || {
                let mut msg = String::new();
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    if msg.len() < 400 && !line.starts_with("Warning: Permanently added") {
                        msg.push_str(line.trim());
                        msg.push(' ');
                    }
                }
                if !msg.is_empty() {
                    let mut s = lock(&err_shared);
                    let msg = msg.trim().to_string();
                    s.error = Some(if gateway {
                        format!("{} {msg}", crate::lang::tr("Gateway:"))
                    } else {
                        msg
                    });
                }
            });
        }
        let Some(stdout) = stdout else { return };
        std::thread::spawn(move || {
            let _keep_open = stdin;
            let mut prev = Prev::default();
            let mut block: Vec<String> = Vec::new();
            let mut inside = false;
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                match line.as_str() {
                    "@@B" => {
                        inside = true;
                        block.clear();
                    }
                    "@@E" if inside => {
                        inside = false;
                        let snap = parse_block(&block, &labels, &mut prev);
                        if let Some(sys) = &snap.unsupported {
                            lock(&shared).error = Some(unsupported_message(sys));
                        } else if snap.mem.is_none() && snap.load.is_none() && snap.uptime.is_none()
                        {
                            lock(&shared).error = Some(if gateway {
                                crate::lang::tr(GATEWAY_NO_EXEC)
                            } else {
                                no_data_message(snap.os.as_deref())
                            });
                        } else {
                            publish(&shared, snap, keep);
                        }
                        ctx.request_repaint();
                    }
                    l if inside && block.len() < 400 => block.push(l.chars().take(400).collect()),
                    _ => {}
                }
            }
            if !stop.load(Ordering::Relaxed) {
                let mut s = lock(&shared);
                if gateway && s.snap.is_none() && s.error.is_none() {
                    // The gateway showed its menu or closed: no exec channel.
                    s.error = Some(crate::lang::tr(GATEWAY_NO_EXEC));
                }
                drop(s);
                lock(&shared).ended = true;
                ctx.request_repaint();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(cpu: &str, rx: u64, up: &str) -> Vec<String> {
        [
            format!("cpu={cpu}"),
            format!("core0={cpu}"),
            format!("core1={cpu}"),
            format!("up={up}"),
            "load=0.84 0.71 0.66".into(),
            "ncpu=8".into(),
            "MemTotal=32000000".into(),
            "MemAvailable=8000000".into(),
            "SwapTotal=4000000".into(),
            "SwapFree=3000000".into(),
            format!("net={rx} 2000"),
            "temp=54000".into(),
            "mnt=l|/|ext4|4096 1000 400".into(),
            "mnt=n|/mnt/nfs|nfs4|slow".into(),
            "mnt=n|/mnt/ok|nfs4|4096 100 50".into(),
            "c0=active".into(),
        ]
        .to_vec()
    }

    #[test]
    fn rates_need_two_readings() {
        let labels = vec!["Nginx".to_string()];
        let mut prev = Prev::default();
        let a = parse_block(
            &block("cpu  100 0 100 800 0 0 0 0", 1000, "100.0"),
            &labels,
            &mut prev,
        );
        assert!(a.cpu.is_none() && a.net.is_none());
        let b = parse_block(
            &block("cpu  200 0 200 1000 0 0 0 0", 6000, "105.0"),
            &labels,
            &mut prev,
        );
        assert!((b.cpu.unwrap() - 50.0).abs() < 0.1);
        assert_eq!(b.cores.len(), 2);
        assert!((b.cores[1] - 50.0).abs() < 0.1);
        assert!(a.cores.is_empty());
        assert!((b.net.unwrap().0 - 1000.0).abs() < 0.1);
        assert_eq!(b.mem.unwrap().0, 24_000_000 * 1024);
        assert_eq!(b.load.unwrap()[0], 0.84);
        assert_eq!(b.temp, Some(54.0));
        assert_eq!(b.custom, vec![("Nginx".to_string(), "active".to_string())]);
    }

    #[test]
    fn freebsd_boottime_takes_sec_not_usec() {
        let out = Command::new("sh")
            .arg("-c")
            .arg(
                "b='{ sec = 1766000000, usec = 123456 } Thu Dec 18 00:00:00 2025'; \
                 echo \"$b\" | sed 's/^[^s]*sec = \\([0-9]*\\).*/\\1/'",
            )
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "1766000000");
        assert!(script(5, &[], false, "freebsd").contains("sed 's/^[^s]*sec = "));
    }

    #[test]
    fn total_cpu_falls_back_to_the_cores() {
        let b = |c: u64| -> Vec<String> {
            vec![
                format!("core0=100 0 {c} 9800 0 0 2"),
                format!("core1=100 0 {c} 9800 0 0 2"),
                "load=1 1 1".into(),
            ]
        };
        let mut prev = Prev::default();
        parse_block(&b(50), &[], &mut prev);
        let s = parse_block(&b(150), &[], &mut prev);
        assert!(s.cpu.is_some() && s.cores.len() == 2);
    }

    #[test]
    fn mounts_keep_network_apart_and_mark_slow() {
        let mut prev = Prev::default();
        let s = parse_block(&block("cpu 1 1 1 1", 0, "1"), &[], &mut prev);
        assert_eq!(s.main_disk().unwrap().path, "/");
        let slow: Vec<_> = s.mounts.iter().filter(|m| m.slow).collect();
        assert_eq!(slow.len(), 1);
        assert_eq!(slow[0].kind, MountKind::Network);
        assert_eq!(s.mounts.len(), 3);
    }

    #[test]
    fn the_script_quotes_custom_commands() {
        let s = script(5, &["echo 'a b'".into()], false, "linux");
        assert!(s.contains("C0='echo '\\''a b'\\'''"));
        assert!(s.contains("sleep 5"));
        assert!(s.contains("timeout 2"));
    }

    /// Runs the real script with the local `sh` and reads two blocks.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_script_runs_and_parses_here() {
        let text = script(30, &["echo hello 'x'".into()], true, "");
        let mut child = Command::new("sh")
            .arg("-s")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .as_mut()
            .unwrap()
            .write_all(text.as_bytes())
            .unwrap();
        let out = child.stdout.take().unwrap();
        let (mut prev, mut block, mut snaps) = (Prev::default(), Vec::new(), Vec::new());
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            match line.as_str() {
                "@@B" => block.clear(),
                "@@E" => {
                    snaps.push(parse_block(&block, &["Hi".to_string()], &mut prev));
                    if snaps.len() == 2 {
                        break;
                    }
                }
                l => block.push(l.to_string()),
            }
        }
        let _ = child.kill();
        let s = &snaps[1];
        assert!(s.mem.is_some() && s.uptime.is_some() && s.load.is_some());
        assert!(
            s.cpu.is_some() && s.net.is_some(),
            "second reading must have rates"
        );
        assert!(!s.cores.is_empty(), "per-core load missing");
        assert!(!s.mounts.is_empty(), "no mounts read");
        assert_eq!(s.custom, vec![("Hi".to_string(), "hello x".to_string())]);
        eprintln!("{s:#?}");
    }

    #[test]
    fn disks_are_listed_fullest_first_without_bind_copies() {
        let m = |path: &str, used: u64, total: u64| Mount {
            path: path.into(),
            kind: MountKind::Local,
            used,
            total,
            fs: "ext4".into(),
            slow: false,
        };
        let s = Snapshot {
            mounts: vec![
                m("/", 50, 100),
                m("/bind", 50, 100),
                m("/home/backup", 98, 100),
                m("/var", 96, 100),
            ],
            ..Default::default()
        };
        let paths: Vec<_> = s.disks().iter().map(|d| d.path.clone()).collect();
        assert_eq!(paths, ["/home/backup", "/var", "/"]);
    }

    #[test]
    fn virtual_mounts_are_hidden_unless_asked() {
        assert!(script(5, &[], false, "").contains("|tmpfs|"));
        assert!(!script(5, &[], true, "").contains("|tmpfs|"));
    }
}
