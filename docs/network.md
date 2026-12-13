# Network

[← Back to the README](../README.md)

<img src="images/network.png" alt="The Network page with a verdict and each check" width="820">

The Network page opens with a verdict in one sentence, such as "Your router isn't answering" or "This network wants you to sign in". It gets there by testing each part of the connection at the same time, so the whole check takes about two seconds:

| Step | How it is tested |
|---|---|
| Adapter | Is a network adapter connected, and did the router hand out an address? A 169.254.x.x address means it didn't. |
| Router | A ping to the default gateway. Many routers ignore pings, so a silent router only counts when nothing beyond it answers either. |
| Internet | Pings to 1.1.1.1 and 8.8.8.8, and a TCP connection on port 443 for networks that block pings. |
| DNS | Your own DNS server, Cloudflare's, and Windows' own test name. If only yours fails, switching DNS fixes it, and the page says so. |
| Sign-in page | The same web check Windows uses (`msftconnecttest.com`). A hotel or train sign-in page shows up here as a redirect. |
| Filter | Addresses resolve and pings work, but connections don't: a firewall, proxy or security product is in the way. |

Below the verdict:

- **Speed test.** Download and upload over four parallel connections to Cloudflare's speed test servers, with live graphs. While it runs, it keeps pinging, so you also get a grade for lag under load (bufferbloat), on the A+ to F scale Waveform's test made popular. A bad grade is the reason calls stutter when someone else is downloading, and the page tells you which router setting fixes it. A test moves a few hundred MB, so skip it on a metered connection.
- **Wi-Fi.** Signal strength in dBm with a plain grade, band and channel, Wi-Fi standard and link rate, and a chart of how crowded each channel is around you. It suggests a quieter channel, and notices when you are on 2.4 GHz while the same network is available on 5 GHz.
- **Is it my Wi-Fi or my internet?** Pings the router and the internet side by side for 15 seconds, then says where loss and jitter start: before the router (Wi-Fi, cable, router) or after it (the line or the provider).
- **DNS comparison.** Your DNS server against Cloudflare, Google, Quad9, AdGuard and OpenDNS: lookup time, cached lookup time, failures, and whether a made-up name gets sent to an ad page instead of "not found".
- **DNS settings.** Switch the active adapter to any of those five, back to the router's DNS, or back to whatever it had before PC Tools first changed it. Each change shows a preview of the exact before and after. The old settings are saved to `%LOCALAPPDATA%\PCTools\dns-backup.json`, and the result is read back from Windows to confirm it took.
- **Network reset.** Resets Winsock and TCP/IP to Windows defaults, the fix of last resort after a VPN or security product breaks the network stack. It needs a restart, and static addresses have to be set again, so it only runs when you ask for it by name.
- **Tools.** Traceroute, with every hop probed at the same time, so 30 hops take about as long as one. Path MTU, the largest packet that gets through unsplit, found by binary search; 1492 bytes means PPPoE and is normal.

> [!NOTE]
> On Windows 11 24H2 and later, Windows hides nearby Wi-Fi networks from apps unless location access is turned on, because they can reveal where you are. If it is off, the Wi-Fi section says so and has a button that opens the right Settings page.
