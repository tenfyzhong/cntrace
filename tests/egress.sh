#!/usr/bin/env bash
set -euo pipefail

fail() {
    printf '%s\n' "$*" >&2
    exit 1
}

[[ "$(uname -s)" == Linux && "$EUID" -eq 0 ]] || fail 'Run this test on Linux with sudo.'
for program in ip dnsmasq tcpdump python3; do
    command -v "$program" >/dev/null || fail "Missing required tool: $program"
done
binary="$(realpath "${1:-target/debug/cntrace}")"
[[ -x "$binary" ]] || fail "Build cntrace before running this test: $binary"

export LC_ALL=C
test_dir="$(mktemp -d)"
probe_namespace="cntrace-probe-$$"
peer_namespace="cntrace-peer-$$"
egress=trace-out
peer_link=trace-peer
tunnel=trace-tunnel
probe_namespace_created=0
peer_namespace_created=0
dns_pid=''
direct_capture=''
tunnel_capture=''

cleanup() {
    local result=$? pid
    trap - EXIT
    for pid in "$direct_capture" "$tunnel_capture" "$dns_pid"; do
        if [[ -n "$pid" ]]; then
            kill -TERM "$pid" 2>/dev/null || true
            wait "$pid" 2>/dev/null || true
        fi
    done
    if ((probe_namespace_created)); then ip netns delete "$probe_namespace" || true; fi
    if ((peer_namespace_created)); then ip netns delete "$peer_namespace" || true; fi
    if ((result)); then
        for log in "$test_dir"/*.log; do
            if [[ -f "$log" ]]; then
                printf '\n%s\n' "$log" >&2
                cat -- "$log" >&2
            fi
        done
    fi
    rm -rf -- "$test_dir"
    exit "$result"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

ip netns add "$probe_namespace"
probe_namespace_created=1
ip netns add "$peer_namespace"
peer_namespace_created=1
ip -n "$probe_namespace" link add "$egress" type veth peer name "$peer_link" netns "$peer_namespace"
ip -n "$probe_namespace" link add "$tunnel" type dummy
ip -n "$probe_namespace" link set lo up
ip -n "$probe_namespace" link set "$egress" up
ip -n "$probe_namespace" link set "$tunnel" up
ip -n "$peer_namespace" link set lo up
ip -n "$peer_namespace" link set "$peer_link" up

target_v4=10.215.0.42
resolver_v4=10.215.0.53
control_v4=10.215.0.99
fake_v4=198.18.0.42
target_v6=fd42:cccc:eeee:2::42
resolver_v6=fd42:cccc:eeee:2::53
control_v6=fd42:cccc:eeee:2::99
blocked_v6=fd42:cccc:eeee:2::100
tcp_port=53
udp_port=33434

configure_family() {
    local family=$1 source=$2 gateway=$3 link_prefix=$4 dummy_source=$5
    local target=$6 resolver=$7 host_prefix=$8
    local -a flags=()
    if [[ "$family" == -6 ]]; then flags=(nodad); fi
    ip -n "$probe_namespace" "$family" addr add "$source/$link_prefix" dev "$egress" "${flags[@]}"
    ip -n "$probe_namespace" "$family" addr add "$dummy_source/$host_prefix" dev "$tunnel" "${flags[@]}"
    ip -n "$peer_namespace" "$family" addr add "$gateway/$link_prefix" dev "$peer_link" "${flags[@]}"
    ip -n "$peer_namespace" "$family" addr add "$target/$host_prefix" dev lo "${flags[@]}"
    ip -n "$peer_namespace" "$family" addr add "$resolver/$host_prefix" dev lo "${flags[@]}"
    ip -n "$probe_namespace" "$family" route add default dev "$tunnel" metric 1
    ip -n "$probe_namespace" "$family" route add default via "$gateway" dev "$egress" metric 100
}
configure_family -4 10.214.0.1 10.214.0.2 24 10.216.0.1 "$target_v4" "$resolver_v4" 32
configure_family -6 fd42:cccc:eeee:1::1 fd42:cccc:eeee:1::2 64 fd42:cccc:eeee:3::1 "$target_v6" "$resolver_v6" 128

# Some kernels honor an IPv6 output interface in the main table only while
# the source is unspecified. Match sockets bound to the direct interface
# explicitly, and leave the ordinary default on the tunnel.
ip -n "$probe_namespace" -6 route add default via fd42:cccc:eeee:1::2 dev "$egress" table 101
ip -n "$probe_namespace" -6 rule add priority 100 oif "$egress" lookup 101
ip -n "$probe_namespace" -6 rule add priority 90 oif "$egress" to "$blocked_v6/128" unreachable

wait_until_ready() {
    local pid=$1 log=$2 marker=$3 attempt
    for ((attempt = 0; attempt < 100; attempt++)); do
        if grep --quiet --fixed-strings -- "$marker" "$log"; then return; fi
        kill -0 "$pid" 2>/dev/null || break
        sleep 0.05
    done
    fail "Process did not become ready: $log"
}

# The peer serves both DNS and a TCP listener. Its closed UDP port returns an
# ICMP Port Unreachable response. The test names are never sent to public DNS.
ip netns exec "$peer_namespace" dnsmasq \
    --conf-file=/dev/null --keep-in-foreground --pid-file= --no-hosts --no-resolv --bind-interfaces \
    --listen-address="$resolver_v4,$target_v4,$resolver_v6,$target_v6" \
    --local=/test/ --address="/host.test/$target_v4" --address="/host.test/$target_v6" \
    --address="/fake.test/$fake_v4" --log-facility=- > "$test_dir/dnsmasq.log" 2>&1 &
dns_pid=$!
wait_until_ready "$dns_pid" "$test_dir/dnsmasq.log" 'started, version'

capture_filter="dst host $target_v4 or dst host $target_v6 or dst host $resolver_v4 or dst host $resolver_v6 or dst host $fake_v4 or dst host $control_v4 or dst host $control_v6 or dst host $blocked_v6"
ip netns exec "$probe_namespace" tcpdump --immediate-mode -n -p -U -i "$egress" -w "$test_dir/direct.pcap" "$capture_filter" > "$test_dir/direct.log" 2>&1 &
direct_capture=$!
ip netns exec "$probe_namespace" tcpdump --immediate-mode -n -p -U -i "$tunnel" -w "$test_dir/tunnel.pcap" "$capture_filter" > "$test_dir/tunnel.log" 2>&1 &
tunnel_capture=$!
wait_until_ready "$direct_capture" "$test_dir/direct.log" 'listening on'
wait_until_ready "$tunnel_capture" "$test_dir/tunnel.log" 'listening on'

trace() {
    local proxy=http://127.0.0.1:9
    ip netns exec "$probe_namespace" env \
        HTTP_PROXY="$proxy" HTTPS_PROXY="$proxy" ALL_PROXY="$proxy" NO_PROXY= \
        http_proxy="$proxy" https_proxy="$proxy" all_proxy="$proxy" no_proxy= \
        "$binary" --lang en -q 1 -m 4 "$@"
}

assert_trace() {
    local label=$1 destination=$2
    shift 2
    trace --json "$@" > "$test_dir/$label.json"
    python3 - "$test_dir/$label.json" "$egress" "$destination" <<'PY'
import json
import sys
from pathlib import Path

path, interface, target = sys.argv[1:]
report = json.loads(Path(path).read_text())
assert report["interface"] == interface, report
assert report["quality"]["reached"] == 1, report
assert len(report["rounds"]) == 1, report
assert any(sample["ip"] == target and sample["target"] for sample in report["rounds"][0]), report
PY
}

assert_rejected() {
    local label=$1 pattern=$2
    shift 2
    if trace "$@" > "$test_dir/$label.log" 2>&1; then
        fail "$label unexpectedly succeeded."
    fi
    grep --quiet --ignore-case --extended-regexp -- "$pattern" "$test_dir/$label.log" \
        || fail "$label failed for an unexpected reason."
}

assert_trace v4-icmp "$target_v4" -4 --dns "$resolver_v4" host.test
assert_trace v4-tcp "$target_v4" -4 -T -p "$tcp_port" --dns "$resolver_v4" host.test
assert_trace v4-udp "$target_v4" -4 -U -p "$udp_port" --dns "$resolver_v4" host.test
assert_trace v6-icmp "$target_v6" -6 --dns "$resolver_v6" host.test
assert_trace v6-tcp "$target_v6" -6 -T -p "$tcp_port" --dns "$resolver_v6" host.test
assert_trace v6-udp "$target_v6" -6 -U -p "$udp_port" --dns "$resolver_v6" host.test
assert_rejected tunnel-selection "$tunnel" -4 -i "$tunnel" --dns "$resolver_v4" host.test
assert_rejected fake 'synthetic|198[.]18[.]0[.]42' -4 --dns "$resolver_v4" fake.test
assert_rejected blocked-v6 'no direct network interface' -6 "$blocked_v6"
assert_rejected blocked-explicit-v6 'no scoped route' -6 -i "$egress" "$blocked_v6"

# The controls prove both captures work and let tcpdump drain before checking
# for leaked packets. The default route must send the unbound control to the dummy.
ip netns exec "$probe_namespace" python3 - "$egress" "$control_v4" "$control_v6" <<'PY'
import os
import socket
import sys

interface, *destinations = sys.argv[1:]
for family, destination in zip((socket.AF_INET, socket.AF_INET6), destinations, strict=True):
    for direct, port in ((True, 45551), (False, 45552)):
        with socket.socket(family, socket.SOCK_DGRAM) as sock:
            if direct:
                sock.setsockopt(socket.SOL_SOCKET, socket.SO_BINDTODEVICE, os.fsencode(interface) + b"\0")
            sock.sendto(b"capture control", (destination, port))
PY

packets() {
    tcpdump -n -r "$test_dir/$1.pcap" -c 1 "$2" 2> "$test_dir/read-pcap.log"
}

wait_for_control() {
    local capture=$1 filter="udp and dst host $2 and dst port $3" output attempt
    for ((attempt = 0; attempt < 100; attempt++)); do
        if output="$(packets "$capture" "$filter")" && [[ -n "$output" ]]; then return; fi
        sleep 0.05
    done
    fail "No captured $capture packet matches $filter"
}

for destination in "$control_v4" "$control_v6"; do
    wait_for_control direct "$destination" 45551
    wait_for_control tunnel "$destination" 45552
done

kill -TERM "$direct_capture" "$tunnel_capture"
wait "$direct_capture"
direct_capture=''
wait "$tunnel_capture"
tunnel_capture=''

require_packet() {
    local capture=$1 filter=$2 output
    output="$(packets "$capture" "$filter")" || fail "Cannot read $capture capture."
    [[ -n "$output" ]] || fail "No captured $capture packet matches $filter"
}

reject_packets() {
    local capture=$1 filter=$2 output
    output="$(packets "$capture" "$filter")" || fail "Cannot read $capture capture."
    [[ -z "$output" ]] || fail "Unexpected $capture packet: $output"
}

require_packet direct "udp and dst host $resolver_v4 and dst port 53"
require_packet direct "udp and dst host $resolver_v6 and dst port 53"
require_packet direct "icmp and icmp[icmptype] = icmp-echo and dst host $target_v4"
require_packet direct "icmp6 and ip6[40] = 128 and dst host $target_v6"
for destination in "$target_v4" "$target_v6"; do
    require_packet direct "tcp and dst host $destination and dst port $tcp_port"
    require_packet direct "udp and dst host $destination and dst port $udp_port"
done
reject_packets direct "dst host $fake_v4 or dst host $blocked_v6"
reject_packets tunnel "dst host $target_v4 or dst host $target_v6 or dst host $resolver_v4 or dst host $resolver_v6 or dst host $fake_v4 or dst host $blocked_v6"
printf '%s\n' 'IPv4 and IPv6 DNS, ICMP, TCP, and UDP used the direct interface.'

# A second NIC has no Internet default, but owns the routes to these peers.
ip -n "$probe_namespace" link add lan0 type veth peer name lan1 netns "$peer_namespace"
ip -n "$probe_namespace" link set lan0 up
ip -n "$peer_namespace" link set lan1 up
ip -n "$probe_namespace" addr add 10.216.0.1/24 dev lan0
ip -n "$peer_namespace" addr add 10.216.0.2/24 dev lan1
ip -n "$probe_namespace" -6 addr add fd42:cccc:eeee:3::1/64 dev lan0 nodad
ip -n "$peer_namespace" -6 addr add fd42:cccc:eeee:3::2/64 dev lan1 nodad
for peer in 10.216.0.2 fd42:cccc:eeee:3::2; do
    for mode in doctor trace; do
        args=()
        if [[ "$mode" == doctor ]]; then args=(--doctor); fi
        trace --json "${args[@]}" "$peer" | python3 -c '
import json, sys
report = json.load(sys.stdin)
assert report["interface"] == "lan0", report
if "quality" in report:
    assert report["quality"]["reached"] == 1, report'
    done
done
printf '%s\n' 'Literal targets used the more specific connected route on the second NIC.'
