complete -c cntrace -s p -l port -d 'Set the TCP or UDP destination port (1–65535).' -r
complete -c cntrace -s q -l queries -d 'Set probes per hop for quick traces or rounds for reports and JSON (1–1000, default 3 or 20 with --report).' -r
complete -c cntrace -s m -l max-hops -d 'Set the maximum hop count (1–254, default: 30).' -r
complete -c cntrace -l timeout -d 'Set the probe timeout in milliseconds (1–60000, default: 1000).' -r
complete -c cntrace -s i -l interface -d 'Use the specified non-tunnel network interface.' -r
complete -c cntrace -l dns -d 'Resolve names through the specified DNS server IP.' -r
complete -c cntrace -l asn-db -d 'Use a custom offline ASN database.' -r -F
complete -c cntrace -l country-db -d 'Use a custom offline country or region database.' -r -F
complete -c cntrace -l lang -d 'Override language detection (auto, en, zh-CN, zh-TW). The default is auto.' -r -f -a "auto\t''
en\t''
zh-CN\t''
zh-TW\t''"
complete -c cntrace -s 4 -l ipv4 -d 'Use IPv4.'
complete -c cntrace -s 6 -l ipv6 -d 'Use IPv6.'
complete -c cntrace -s T -l tcp -d 'Use TCP probes.'
complete -c cntrace -s U -l udp -d 'Use UDP probes.'
complete -c cntrace -s r -l report -d 'Show a multi-round route quality report.'
complete -c cntrace -s j -l json -d 'Write language-independent JSON.'
complete -c cntrace -l no-color -d 'Disable terminal colors.'
complete -c cntrace -l doctor -d 'Check permissions, interface, routes, and DNS configuration.'
complete -c cntrace -s h -l help -d 'Print help.'
complete -c cntrace -s V -l version -d 'Print version.'
