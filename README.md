# cntrace

English · [简体中文](README.zh-CN.md)

[![CI](https://github.com/tenfyzhong/cntrace/actions/workflows/test.yml/badge.svg)](https://github.com/tenfyzhong/cntrace/actions/workflows/test.yml)

Trace one IP address or domain from your computer. See the responding networks,
which hops contributed to the route classification, and how often probes reached
the destination. The Rust CLI runs on Linux, macOS and Windows (x86-64 and ARM64).

## Ask an agent to install and test cntrace

Copy this prompt into an agent that can run commands on your computer.
Replace `example.com` in the first line with the IP address or domain you want to test.

```text
Install cntrace on this computer and test the route to example.com.

1. Check the OS and CPU architecture. If cntrace is installed, go to step 3.
   On macOS or Linux with Homebrew, run brew install tenfyzhong/tap/cntrace
   if needed. Use the matching bottle when available.
2. Without Homebrew, download the matching Linux, macOS or Windows archive
   for x86_64 or arm64 and SHA256SUMS from the same stable release at
   https://github.com/tenfyzhong/cntrace/releases/latest. Verify the archive's
   SHA-256 before extracting it. Stop on a mismatch. Install the executable
   in a user-owned bin directory and use its full path if needed.
3. Run cntrace --version and cntrace --doctor. Report the version, interface
   and readiness. Keep VPN, proxy, firewall and routing settings unchanged.
   If permissions or a direct route are missing, explain what blocked the test.
4. Substitute the address from the first line for TARGET in both commands.
   Run cntrace --report --json TARGET locally. If the destination never
   responds to ICMP, try cntrace --tcp --port 443 --json TARGET once.
5. In my language, summarize the actual measurements for each protocol.
   Include the AS path, carrier evidence, arrival rate, average RTT, P95,
   jitter and loss. Treat CN2 GIA/GT as estimates. Distinguish unanswered
   intermediate hops from destination loss. Do not infer the reverse path.
   If a step fails, report the error and leave unavailable results unknown.
```

## Install

```sh
brew install tenfyzhong/tap/cntrace
cntrace --doctor
cntrace example.com
```

Homebrew selects a matching bottle when available. You can also download an
archive from [GitHub Releases](https://github.com/tenfyzhong/cntrace/releases),
verify its SHA-256 against `SHA256SUMS`, and extract the executable. Linux
archives target glibc. Windows archives include `cntrace.exe`.

| System | Probe requirements |
| --- | --- |
| macOS | Use a regular terminal with an active Wi-Fi or Ethernet interface. |
| Linux | Install `iproute2`. Probes require `CAP_NET_RAW` or root. For a one-off trace, use `sudo cntrace example.com` with a trusted installation. |
| Windows | Run an elevated terminal. Local firewall policy can affect ICMP replies. |

### Shell completions

Homebrew installs Bash, Zsh and Fish completions with the executable. Open a
new shell and type `cntrace --rep` followed by Tab to complete `--report`.
For language choices, try `cntrace --lang zh-` followed by Tab.

If your shell does not already load Homebrew completions, use the corresponding
setup below. For a manual install, use the files in the archive's
`completions/` directory.

| Shell | Homebrew setup | Manual install |
| --- | --- | --- |
| Bash | Source `"$(brew --prefix)/etc/bash_completion.d/cntrace"` in your Bash profile. | Source `cntrace.bash` from its extracted location. |
| Zsh | Add `fpath=("$(brew --prefix)/share/zsh/site-functions" $fpath)` before `autoload -Uz compinit && compinit`. | Copy `_cntrace` into a directory on `$fpath` before running `compinit`. |
| Fish | Include Homebrew's `share` directory in `XDG_DATA_DIRS` or source `"$(brew --prefix)/share/fish/vendor_completions.d/cntrace.fish"`. | Copy `cntrace.fish` into `~/.config/fish/completions/`. |

## Trace a path

```sh
cntrace 1.1.1.1
cntrace -6 2606:4700:4700::1111
cntrace -T -p 443 example.com
cntrace -U -p 33434 example.com
cntrace -r -q 30 example.com
cntrace --json example.com > trace.json
cntrace --lang zh-TW --help
```

Quick traces print one line per hop. By default, cntrace sends three ICMP
probes at each TTL and prints the results in send order before moving on.
Each probe has a fixed-width RTT column. A timeout shows as `*` and a local
send failure as `!` in that column. The IP column shows the first responder.
If a different address replies, its details appear at the end of the row
with the probe number, such as `#2` for the second probe. The trace
stops after finishing the first hop with a destination reply or reaching
the hop limit. The route and quality summary appears once at the end.

Use `-q` (1–1000) to set probes per hop. For `--json` and `--report`, it sets
the number of complete rounds instead. These modes print one final result
and default to three rounds, or 20 with `--report`. Use `-m` to set the hop
limit (1–254, default 30) and `--timeout` for the timeout in milliseconds
(default 1000). Use `-4` or `-6`
to select a family. Hostnames try IPv4 first. TCP defaults to port 443 and
UDP to 33434.

**Direction matters.** All three protocols trace the path from the machine
running cntrace. A TCP response, including a refusal, can identify the
destination. A UDP destination can return an ICMP port-unreachable message.
Neither reveals the intermediate hops on the return path. To compare directions,
run cntrace on each end against the other end's reachable IP. NAT and firewalls
may hide the final hop. There are no remote agents or preset test targets.

### Direct connections

cntrace checks the kernel route and binds probe and DNS sockets to the selected
interface and source address. It uses no HTTP or SOCKS proxy. If a tunnel is
preferred by the OS, cntrace looks for a usable direct link. It stops if the
choice is ambiguous, the scoped route fails, or a required socket cannot be
bound. It never changes the system routing table or turns off a VPN.

```sh
cntrace --doctor -4
cntrace --doctor --interface en0 1.1.1.1
cntrace --interface en0 --dns 192.168.1.1 example.com
```

Replace `en0` and the resolver address with values for your network. On Windows
you can supply an adapter's friendly name. Diagnostics inspect local permissions,
interfaces and DNS settings. A literal target also checks its scoped route.
Diagnostics send no test probes and do not guarantee a DNS response.

Names go to a resolver on the selected link or the server given by `--dns`,
using DNS on port 53. Literal IPs skip DNS. A local DNS stub or a synthetic
answer in 198.18.0.0/15 can cause a lookup to fail. In that case specify a
reachable resolver or use a real IP. Interface binding controls the local socket.
Transparent gateways, system packet filters and upstream routing can still
affect traffic. Virtual machines and containers see only their own interfaces.

### Read the results

Each row identifies a TTL, responder, ASN, network and country or region when
available. Timeouts can reflect ICMP filtering or rate limiting. Look at later
hops and the destination before interpreting intermediate loss.

For the summary, the first probe at each hop forms the first sample path,
the second forms the next, and so on. Each path counts as one round for
statistics and route classification. The network path shows the sample
path with the most replies.

- **Arrival rate** counts rounds with a destination response divided by rounds
  that sent at least one probe. A completed trace can have zero arrivals.
- **Hop loss** is the percentage of sent probes without answers at that TTL.
  Local send failures are counted separately. Latency uses received replies.
- **Jitter** is the mean absolute difference between consecutive measured RTTs
  in milliseconds. It requires two replies. P95 uses the nearest rank.
- **Path changes** indicate different responders at the same TTL. Load balancing
  is one possible cause. The JSON report retains individual rounds, statistics
  and the evidence as one-based `[round, ttl]` pairs.

An example of a carrier transition is `AS9808 → AS58807`. The first network
is China Mobile CMNET and the second is CMIN2. Other labels include China
Unicom AS9929, China Telecom 163 (AS4134) and CN2 (AS4809).

CN2 GIA and GT share AS4809. The estimate excludes terminal replies and
requires at least two independent IPv4 rounds supporting the same tier.
Each round must show a transition between mainland China and an overseas
network within the backbone segment or at the adjacent overseas upstream.
The backbone addresses in each qualifying segment must be distinct.

| Estimate | Required backbone evidence within each qualifying round |
| --- | --- |
| Likely GIA | At least three consecutive, distinct CN2 backbone addresses in 59.43.0.0/16. |
| Likely GT | At least two adjacent mainland 163 hops in 202.97.0.0/18 or 202.97.64.0/19 adjoining at least two CN2 hops. |
| Tier unknown | Insufficient complete segments, contradictory evidence or only an AS4809 observation. |

A missing hop breaks a segment. Different rounds cannot fill gaps in one
another. Conflicting ASN and prefix evidence prevents a tier estimate.
Geolocation is approximate and even a repeated pattern cannot establish a
carrier's commercial service level.

### Language and data

Use `--lang en`, `--lang zh-CN` or `--lang zh-TW` to override detection.
Automatic selection checks `LC_ALL`, `LC_MESSAGES`, `LANGUAGE`, then `LANG`,
followed by the system language. Chinese locales with a script tag follow
`Hans` (Simplified) or `Hant` (Traditional). Without a script tag, Taiwan,
Hong Kong and Macao use Traditional Chinese and other Chinese locales use
Simplified Chinese. Other languages use English. JSON fields and identifiers
stay the same across locales.
Set `NO_COLOR` or use `--no-color` for plain text.

The binary includes [DB-IP](https://db-ip.com) ASN Lite and Country Lite.
Hop IPs stay local for lookups. Supply compatible MMDB or gzip-compressed MMDB
files with `--asn-db` and `--country-db`. Each database has a 128 MiB
uncompressed limit. See [data sources and checksums](https://github.com/tenfyzhong/cntrace/blob/main/data/README.md).

[Contributing](https://github.com/tenfyzhong/cntrace/blob/main/CONTRIBUTING.md) · [License](LICENSE) · [Third-party notices](THIRD_PARTY.md)
