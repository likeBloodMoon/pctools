//! Network settings: switch DNS, go back, and reset the network stack.
//!
//! DNS changes apply to the primary adapter (the one with the default
//! route). Before the first change to an adapter its settings are saved to
//! `%LOCALAPPDATA%\PCTools\dns-backup.json`, so "Restore" can put back
//! exactly what was there, even after a restart.

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use pctools_core::action::{Action, ActionContext, ActionResult, Change, Mode, Risk, Status};
use pctools_core::net::dns::{CLOUDFLARE_FILTERED, PUBLIC_RESOLVERS, Resolver};
use pctools_core::net::{Adapter, DnsConfig, NetProbe, primary_adapter};

use crate::process::run_hidden;

#[derive(Clone, Copy)]
enum Target {
    Preset(&'static Resolver),
    Automatic,
    Restore,
}

struct SetDns {
    id: &'static str,
    title: &'static str,
    description: &'static str,
    target: Target,
}

pub fn registry() -> Vec<Box<dyn Action>> {
    const PRESETS: [(&str, &str, &str); 5] = [
        (
            "dns-cloudflare",
            "Use Cloudflare DNS",
            "1.1.1.1. Usually the fastest, and it keeps no logs of your IP address.",
        ),
        ("dns-google", "Use Google DNS", "8.8.8.8. Reliable everywhere."),
        (
            "dns-quad9",
            "Use Quad9 DNS",
            "9.9.9.9. Refuses to look up known malware and phishing sites.",
        ),
        (
            "dns-adguard",
            "Use AdGuard DNS",
            "94.140.14.14. Blocks ads and trackers for every app on this PC.",
        ),
        (
            "dns-opendns",
            "Use OpenDNS",
            "208.67.222.222. Cisco's service, with optional family filtering.",
        ),
    ];
    let mut list: Vec<Box<dyn Action>> = PRESETS
        .iter()
        .zip(PUBLIC_RESOLVERS)
        .map(|(&(id, title, description), r)| {
            Box::new(SetDns {
                id,
                title,
                description,
                target: Target::Preset(r),
            }) as Box<dyn Action>
        })
        .collect();
    list.push(Box::new(SetDns {
        id: "dns-cloudflare-malware",
        title: "Use Cloudflare DNS, blocking malware",
        description: "1.1.1.2. Cloudflare's filtered servers refuse to look up known malware and phishing sites.",
        target: Target::Preset(&CLOUDFLARE_FILTERED[0]),
    }));
    list.push(Box::new(SetDns {
        id: "dns-cloudflare-family",
        title: "Use Cloudflare DNS, blocking malware and adult content",
        description: "1.1.1.3. 1.1.1.1 for Families: also refuses adult sites, for every browser and app on this PC.",
        target: Target::Preset(&CLOUDFLARE_FILTERED[1]),
    }));
    list.push(Box::new(SetDns {
        id: "dns-automatic",
        title: "Use the router's DNS",
        description: "Go back to the DNS servers the router hands out. The Windows default.",
        target: Target::Automatic,
    }));
    list.push(Box::new(SetDns {
        id: "dns-restore",
        title: "Restore previous DNS",
        description: "Put back the DNS settings this adapter had before PC Tools first changed them.",
        target: Target::Restore,
    }));
    list.push(Box::new(NetworkReset));
    list
}

fn backup_path() -> PathBuf {
    pctools_core::data_dir().join("dns-backup.json")
}

fn load_backups() -> BTreeMap<String, DnsConfig> {
    std::fs::read(backup_path())
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn save_backups(map: &BTreeMap<String, DnsConfig>) -> std::io::Result<()> {
    let path = backup_path();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, serde_json::to_vec_pretty(map).unwrap_or_default())
}

/// The netsh calls that set one IP version's DNS servers. The interface is
/// named by index, so adapter names with spaces or quotes cannot break them.
fn netsh_dns(index: u32, family: &str, servers: Option<&[IpAddr]>) -> Vec<Vec<String>> {
    let base = |verb: &str| {
        vec![
            "interface".to_string(),
            family.into(),
            verb.into(),
            "dnsservers".into(),
            format!("name={index}"),
        ]
    };
    match servers {
        None | Some([]) => vec![[base("set"), vec!["source=dhcp".into()]].concat()],
        Some([first, rest @ ..]) => {
            let mut cmds = vec![
                [
                    base("set"),
                    vec![
                        "source=static".into(),
                        format!("address={first}"),
                        "register=primary".into(),
                        "validate=no".into(),
                    ],
                ]
                .concat(),
            ];
            for (i, ip) in rest.iter().enumerate() {
                cmds.push(
                    [
                        base("add"),
                        vec![format!("address={ip}"), format!("index={}", i + 2), "validate=no".into()],
                    ]
                    .concat(),
                );
            }
            cmds
        }
    }
}

fn desired(target: Target, adapter: &Adapter) -> Result<DnsConfig, String> {
    Ok(match target {
        Target::Preset(r) => DnsConfig {
            ipv4: Some(r.ipv4.iter().map(|&a| IpAddr::V4(a)).collect()),
            ipv6: Some(r.ipv6.iter().map(|&a| IpAddr::V6(a)).collect()),
        },
        Target::Automatic => DnsConfig::default(),
        Target::Restore => load_backups()
            .remove(&adapter.id)
            .ok_or("There is no saved DNS setting for this adapter.")?,
    })
}

impl Action for SetDns {
    fn id(&self) -> &'static str {
        self.id
    }
    fn title(&self) -> &'static str {
        self.title
    }
    fn description(&self) -> &'static str {
        self.description
    }
    fn needs_admin(&self) -> bool {
        true
    }
    fn risk(&self) -> Risk {
        Risk::Low
    }
    fn undo(&self) -> Option<pctools_core::journal::Undo> {
        (!matches!(self.target, Target::Restore)).then_some(pctools_core::journal::Undo::Dns)
    }

    fn execute(&self, mode: Mode, ctx: &ActionContext) -> ActionResult {
        let started = Instant::now();
        let finish = |status, detail: String| {
            let mut r = ActionResult::simple(self.id, mode, status, detail);
            r.duration_ms = started.elapsed().as_millis() as u64;
            r
        };
        let adapters = match crate::WindowsNet.adapters() {
            Ok(a) => a,
            Err(e) => return finish(Status::Failed, format!("{e:#}")),
        };
        let Some(adapter) = primary_adapter(&adapters) else {
            return finish(Status::Failed, "No connected network adapter.".into());
        };
        let current = match crate::dns_config(&adapter.id) {
            Ok(c) => c,
            Err(e) => return finish(Status::Failed, format!("{e:#}")),
        };
        let mut want = match desired(self.target, adapter) {
            Ok(w) => w,
            Err(e) => return finish(Status::Skipped, e),
        };
        // IPv6 turned off on this adapter: leave its (unused) setting alone.
        if adapter.ipv6.is_empty() {
            want.ipv6 = current.ipv6.clone();
        }
        if want == current {
            return finish(Status::Skipped, format!("{} already uses {}.", adapter.name, current.describe()));
        }
        let change = Change {
            target: adapter.name.clone(),
            what: format!("DNS from {} to {}", current.describe(), want.describe()),
            bytes: None,
        };
        let mut result = finish(Status::Success, String::new());
        result.changes.push(change);
        if mode == Mode::Preview {
            result.detail = format!("Would switch {} to {}.", adapter.name, want.describe());
            return result;
        }
        if !ctx.is_admin {
            return finish(Status::Failed, "Changing DNS needs administrator rights.".into());
        }

        // Save what was there before the first change; a restore clears it.
        let mut backups = load_backups();
        if matches!(self.target, Target::Restore) {
            backups.remove(&adapter.id);
        } else {
            backups.entry(adapter.id.clone()).or_insert(current);
        }
        if let Err(e) = save_backups(&backups) {
            return finish(
                Status::Failed,
                format!("Could not save the current settings first, so nothing was changed: {e}"),
            );
        }

        for (family, servers) in [("ipv4", &want.ipv4), ("ipv6", &want.ipv6)] {
            for args in netsh_dns(adapter.index, family, servers.as_deref()) {
                let args: Vec<&str> = args.iter().map(String::as_str).collect();
                match run_hidden("netsh", &args, Duration::from_secs(20)) {
                    Ok(out) if out.code == Some(0) => {}
                    Ok(out) => return finish(Status::Failed, format!("netsh {} failed: {}", args.join(" "), out.stdout.trim())),
                    Err(e) => return finish(Status::Failed, e),
                }
            }
        }
        let _ = run_hidden("ipconfig", &["/flushdns"], Duration::from_secs(10));
        let now = crate::dns_config(&adapter.id).unwrap_or_default();
        if now != want {
            return finish(
                Status::Warning,
                format!("Windows reports {} now, not what was asked for.", now.describe()),
            );
        }
        result.detail = format!("{} now uses {}.", adapter.name, want.describe());
        result.duration_ms = started.elapsed().as_millis() as u64;
        result
    }
}

/// Winsock catalogue and TCP/IP stack reset, plus a DNS cache flush. The
/// fix of last resort for "connected but nothing loads" after VPN or
/// security software left the stack broken. Needs a restart.
struct NetworkReset;

const RESET_STEPS: [(&str, &[&str]); 4] = [
    ("Clear the DNS cache", &["ipconfig", "/flushdns"]),
    ("Reset the Winsock catalogue", &["netsh", "winsock", "reset"]),
    ("Reset IPv4 settings", &["netsh", "int", "ipv4", "reset"]),
    ("Reset IPv6 settings", &["netsh", "int", "ipv6", "reset"]),
];

impl Action for NetworkReset {
    fn id(&self) -> &'static str {
        "network-reset"
    }
    fn title(&self) -> &'static str {
        "Reset the network stack"
    }
    fn description(&self) -> &'static str {
        "Resets Winsock and TCP/IP to Windows defaults. Static IP addresses and some VPN adapters have to be set up again, and a restart is needed."
    }
    fn needs_admin(&self) -> bool {
        true
    }
    fn risk(&self) -> Risk {
        Risk::ByNameOnly
    }

    fn execute(&self, mode: Mode, ctx: &ActionContext) -> ActionResult {
        let started = Instant::now();
        let mut result = ActionResult::simple(self.id(), mode, Status::Success, "");
        for (what, cmd) in RESET_STEPS {
            result.changes.push(Change {
                target: cmd.join(" "),
                what: what.into(),
                bytes: None,
            });
        }
        if mode == Mode::Preview {
            result.detail = "Would reset Winsock and TCP/IP; a restart finishes it.".into();
        } else if !ctx.is_admin {
            result.status = Status::Failed;
            result.detail = "Resetting the network needs administrator rights.".into();
        } else {
            let failed: Vec<&str> = RESET_STEPS
                .iter()
                .filter(|(_, cmd)| !matches!(run_hidden(cmd[0], &cmd[1..], Duration::from_secs(60)), Ok(o) if o.code == Some(0)))
                .map(|(what, _)| *what)
                .collect();
            result.restart_required = true;
            (result.status, result.detail) = if failed.is_empty() {
                (Status::Success, "Network reset. Restart the PC to finish.".into())
            } else {
                (
                    Status::Warning,
                    format!("Done, except: {}. Restart the PC to finish.", failed.join(", ")),
                )
            };
        }
        result.duration_ms = started.elapsed().as_millis() as u64;
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn netsh_arguments() {
        let ips: Vec<IpAddr> = vec!["1.1.1.1".parse().unwrap(), "1.0.0.1".parse().unwrap()];
        let cmds = netsh_dns(12, "ipv4", Some(&ips));
        assert_eq!(
            cmds[0].join(" "),
            "interface ipv4 set dnsservers name=12 source=static address=1.1.1.1 register=primary validate=no"
        );
        assert_eq!(
            cmds[1].join(" "),
            "interface ipv4 add dnsservers name=12 address=1.0.0.1 index=2 validate=no"
        );
        assert_eq!(
            netsh_dns(3, "ipv6", None)[0].join(" "),
            "interface ipv6 set dnsservers name=3 source=dhcp"
        );
        assert_eq!(netsh_dns(3, "ipv6", Some(&[])).len(), 1);
    }

    #[test]
    fn presets_line_up_with_resolvers() {
        let reg = registry();
        assert_eq!(reg.len(), PUBLIC_RESOLVERS.len() + CLOUDFLARE_FILTERED.len() + 3);
        for (action, r) in reg.iter().zip(PUBLIC_RESOLVERS) {
            assert_eq!(action.id(), format!("dns-{}", r.id));
            assert!(action.description().starts_with(&r.ipv4[0].to_string()), "{}", action.id());
        }
        assert!(reg.iter().all(|a| a.needs_admin()));
        assert_eq!(reg.iter().filter(|a| a.risk() == Risk::ByNameOnly).count(), 1);
    }

    #[test]
    fn preview_off_windows_fails_cleanly() {
        let r = registry()[0].preview(&ActionContext::default());
        if cfg!(not(windows)) {
            assert_eq!(r.status, Status::Failed);
        }
        assert!(r.changes.is_empty() || r.status == Status::Success);
    }
}
