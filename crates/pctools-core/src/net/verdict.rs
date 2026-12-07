//! The layered verdict: the first layer that fails, in words.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Layer {
    Adapter,
    Router,
    Internet,
    Dns,
    /// A captive portal: the network wants a sign-in first.
    SignIn,
    /// Something between here and the web alters or blocks traffic.
    Filter,
    /// Nothing failed.
    None,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum WebProbe {
    Ok {
        ms: f64,
    },
    /// The probe was redirected: a sign-in page.
    Redirect {
        status: u16,
        location: String,
    },
    /// Something answered, but not with Microsoft's text.
    Unexpected {
        status: u16,
        snippet: String,
    },
    Failed(String),
}

impl WebProbe {
    pub fn describe(&self) -> String {
        match self {
            WebProbe::Ok { ms } => format!("Microsoft Connect Test received in {ms:.0} ms"),
            WebProbe::Redirect { status, location } => format!("Redirected ({status}) to {location}"),
            WebProbe::Unexpected { status, snippet } => format!("Got HTTP {status} with other content: {snippet}"),
            WebProbe::Failed(e) => format!("No answer: {e}"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ConnectivityInputs {
    pub adapter_up: bool,
    /// Connected, but only a 169.254.x.x address: DHCP failed.
    pub apipa: bool,
    pub has_gateway: bool,
    /// `None` when there is no gateway to ping.
    pub gateway_ping: Option<bool>,
    pub internet_ping: bool,
    pub internet_tcp: bool,
    pub system_dns: bool,
    pub public_dns: bool,
    /// `None` when the lookup failed outright.
    pub ncsi_dns_correct: Option<bool>,
    pub web: WebProbe,
}

#[derive(Debug, Clone, Serialize)]
pub struct Verdict {
    pub layer: Layer,
    pub healthy: bool,
    pub title: String,
    pub advice: String,
    /// Things worth knowing that did not decide the verdict.
    pub notes: Vec<String>,
}

fn v(layer: Layer, title: &str, advice: &str) -> Verdict {
    Verdict {
        layer,
        healthy: layer == Layer::None,
        title: title.into(),
        advice: advice.into(),
        notes: Vec::new(),
    }
}

pub fn verdict(i: &ConnectivityInputs) -> Verdict {
    let internet = i.internet_ping || i.internet_tcp;
    let mut verdict = if !i.adapter_up && !internet {
        if i.apipa {
            v(
                Layer::Adapter,
                "Connected, but the router gave no address",
                "The adapter has a 169.254.x.x address, which means DHCP did not answer. Restart the router, or unplug and replug the cable.",
            )
        } else {
            v(
                Layer::Adapter,
                "No network connection",
                "No adapter is connected. Check the cable or join a Wi-Fi network.",
            )
        }
    } else if !i.has_gateway && !internet {
        v(
            Layer::Router,
            "No router on this network",
            "The adapter is connected but has no default gateway. Reconnect, or check a static IP setup.",
        )
    } else if i.gateway_ping == Some(false) && !internet {
        v(
            Layer::Router,
            "Your router isn't answering",
            "The connection is up but the router does not reply. Check the Wi-Fi signal or the cable, then restart the router.",
        )
    } else if !internet {
        v(
            Layer::Internet,
            "No internet beyond your router",
            "The router answers but nothing past it does. This is almost always the modem, the line or the provider: restart the modem, then check your provider's status page.",
        )
    } else if !i.system_dns && i.public_dns {
        v(
            Layer::Dns,
            "Your DNS server isn't working",
            "The internet works and a public DNS server answers, but the DNS server your PC uses does not. Switching to a public DNS (Network settings, below) fixes this.",
        )
    } else if !i.system_dns {
        v(
            Layer::Dns,
            "DNS is failing",
            "No DNS server answers, including public ones. A firewall, VPN or security product may be blocking port 53.",
        )
    } else if let WebProbe::Redirect { location, .. } = &i.web {
        let mut verdict = v(
            Layer::SignIn,
            "This network wants you to sign in",
            "A sign-in page (captive portal) is intercepting web traffic. Open a browser and go to http://neverssl.com to bring the page up.",
        );
        verdict.notes.push(format!("Redirected to {location}"));
        verdict
    } else if let WebProbe::Unexpected { status, .. } = &i.web {
        v(
            Layer::Filter,
            "Something is intercepting web traffic",
            &format!(
                "Windows' connection test got a different page back (HTTP {status}). A sign-in page, proxy or web filter is in the way."
            ),
        )
    } else if let WebProbe::Failed(_) = &i.web
        && !i.internet_tcp
    {
        v(
            Layer::Filter,
            "Traffic is being blocked",
            "Addresses resolve and pings get through, but connections do not. A firewall, proxy or security product is filtering traffic.",
        )
    } else {
        v(Layer::None, "Connected to the internet", "Every layer answered normally.")
    };

    if verdict.healthy {
        if i.gateway_ping == Some(false) {
            verdict
                .notes
                .push("Your router ignores pings. Many do; the internet works, so this is harmless.".into());
        }
        if !i.internet_ping && i.internet_tcp {
            verdict
                .notes
                .push("Pings to the internet are blocked on this network, but connections work.".into());
        }
        if i.ncsi_dns_correct == Some(false) {
            verdict.notes.push("Your DNS answered Windows' test name with a different address. A DNS filter or ad blocker can do this; Windows may then show \"No internet\" wrongly.".into());
        }
        if let WebProbe::Failed(e) = &i.web {
            verdict.notes.push(format!(
                "Windows' own web check failed ({e}), so the taskbar may show \"No internet\" although you are online."
            ));
        }
    }
    verdict
}

#[cfg(test)]
mod tests {
    use super::*;

    fn healthy() -> ConnectivityInputs {
        ConnectivityInputs {
            adapter_up: true,
            apipa: false,
            has_gateway: true,
            gateway_ping: Some(true),
            internet_ping: true,
            internet_tcp: true,
            system_dns: true,
            public_dns: true,
            ncsi_dns_correct: Some(true),
            web: WebProbe::Ok { ms: 30.0 },
        }
    }

    #[test]
    fn each_layer_is_named() {
        type Case = (Box<dyn Fn(&mut ConnectivityInputs)>, Layer, &'static str);
        let cases: Vec<Case> = vec![
            (Box::new(|_| {}), Layer::None, "Connected"),
            (
                Box::new(|i| {
                    i.adapter_up = false;
                    i.internet_ping = false;
                    i.internet_tcp = false
                }),
                Layer::Adapter,
                "No network connection",
            ),
            // Traffic gets out, so the adapter list was wrong, not the network.
            (Box::new(|i| i.adapter_up = false), Layer::None, "Connected"),
            (
                Box::new(|i| {
                    i.adapter_up = false;
                    i.apipa = true;
                    i.internet_ping = false;
                    i.internet_tcp = false
                }),
                Layer::Adapter,
                "no address",
            ),
            (
                Box::new(|i| {
                    i.gateway_ping = Some(false);
                    i.internet_ping = false;
                    i.internet_tcp = false
                }),
                Layer::Router,
                "router isn't answering",
            ),
            (
                Box::new(|i| {
                    i.internet_ping = false;
                    i.internet_tcp = false
                }),
                Layer::Internet,
                "beyond your router",
            ),
            (Box::new(|i| i.system_dns = false), Layer::Dns, "DNS server isn't working"),
            (
                Box::new(|i| {
                    i.system_dns = false;
                    i.public_dns = false
                }),
                Layer::Dns,
                "DNS is failing",
            ),
            (
                Box::new(|i| {
                    i.web = WebProbe::Redirect {
                        status: 302,
                        location: "http://login.hotel/".into(),
                    }
                }),
                Layer::SignIn,
                "sign in",
            ),
            (
                Box::new(|i| {
                    i.web = WebProbe::Unexpected {
                        status: 200,
                        snippet: "<html>".into(),
                    }
                }),
                Layer::Filter,
                "intercepting",
            ),
            (
                Box::new(|i| {
                    i.web = WebProbe::Failed("reset".into());
                    i.internet_tcp = false
                }),
                Layer::Filter,
                "blocked",
            ),
        ];
        for (change, layer, text) in cases {
            let mut inputs = healthy();
            change(&mut inputs);
            let v = verdict(&inputs);
            assert_eq!(v.layer, layer, "{}", v.title);
            assert!(v.title.contains(text), "{:?}: {}", layer, v.title);
            assert_eq!(v.healthy, layer == Layer::None);
        }
    }

    #[test]
    fn a_router_that_ignores_pings_is_not_a_failure() {
        let mut i = healthy();
        i.gateway_ping = Some(false);
        let v = verdict(&i);
        assert!(v.healthy);
        assert!(v.notes[0].contains("ignores pings"));
    }

    #[test]
    fn blocked_pings_with_working_connections_are_healthy() {
        let mut i = healthy();
        i.internet_ping = false;
        let v = verdict(&i);
        assert!(v.healthy && v.notes.iter().any(|n| n.contains("Pings to the internet are blocked")));
    }

    #[test]
    fn a_filtering_dns_and_a_failing_windows_check_are_noted() {
        let mut i = healthy();
        i.ncsi_dns_correct = Some(false);
        i.web = WebProbe::Failed("timed out".into());
        let v = verdict(&i);
        assert!(v.healthy);
        assert_eq!(v.notes.len(), 2);
    }

    #[test]
    fn no_gateway_but_working_internet_is_fine() {
        // Some VPN and mobile setups route without a classic gateway.
        let mut i = healthy();
        i.has_gateway = false;
        i.gateway_ping = None;
        assert!(verdict(&i).healthy);
    }
}
