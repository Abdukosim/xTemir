# Server status banner

The **Status** button in the toolbar (before the Sessions Hub button) opens a
banner above the terminal of an SSH tab: CPU with a graph, memory, disk,
network speed, temperature, load and uptime. The pin keeps it on top of every
SSH tab. It is a module: switch it on or off in Options > Plugins; its page is
Options > Window > Server status.

## Sources

- **SSH** (default). A second `ssh` connection (never the terminal's) runs a
  small read-only shell loop that reads `/proc`, `/sys` and the mounts. Saved
  passwords are handed over like for the terminal; without one only keys and
  the agent work. Linux servers only.
- **Zabbix**. Address and API token in the settings page (Zabbix 6.4+). The
  host is found by the session name, then by its address. Uses the system `curl`.

Network mounts (NFS, SMB, sshfs, ...) are read with `timeout 2 stat -f`, so a
dead server cannot freeze the reader. A mount that does not answer shows a
yellow "NFS slow". Network disks are listed under "+N more", not in Disk.

## Disks

The Disk card shows the root disk and the fullest one. Under the cards every
local disk has its own row (name, bar, used / total, percent), fullest first;
"+N disks" opens the rest. Yellow from 80%, red from 90% (`disk_warn`,
`disk_crit`). tmpfs, udev, overlay and similar mounts are hidden; set
`virtual_disks = true` in `[general]` to list them.

## status_theme.toml

Lives next to the settings file, reloads when saved. Choose which metrics show
and their order, add your own commands, colours and warning levels:

```toml
[general]
metrics = ["cpu", "memory", "disk", "net"]

[[custom]]
label = "Nginx"
command = "systemctl is-active nginx"
```
