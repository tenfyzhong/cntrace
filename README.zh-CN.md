# cntrace

[English](README.md) · 简体中文

[![CI](https://github.com/tenfyzhong/cntrace/actions/workflows/test.yml/badge.svg)](https://github.com/tenfyzhong/cntrace/actions/workflows/test.yml)

从当前电脑追踪到一个 IP 或域名的路径，查看每一跳的 AS 号、经过的运营商网络，以及到达目标的成功率和延迟。cntrace 使用 Rust 编写，支持 Linux、macOS 和 Windows 的 x86_64 与 ARM64 架构。

## 让 Agent 帮你安装并测试

把下面的提示词复制给能在你电脑上运行命令的 Agent。只需将第一行的 `example.com` 换成要测的 IP 或域名，也可以直接用示例域名试跑。

```text
请在这台电脑上安装 cntrace，测试本机到 example.com 的网络质量。

1. 检查操作系统和 CPU 架构。若已安装 cntrace，直接跳到第 3 步。
   如果 macOS 或 Linux 上有 Homebrew，运行 brew install tenfyzhong/tap/cntrace，
   让 Homebrew 自动选择匹配的预编译包。
2. 若需要手动安装，从 https://github.com/tenfyzhong/cntrace/releases/latest
   下载与系统和架构匹配的压缩包和同一版本的 SHA256SUMS。
   先核对 SHA-256，校验失败立即停止。解压后把可执行文件放到当前用户的
   可执行文件目录，必要时使用完整路径运行。
3. 运行 cntrace --version 和 cntrace --doctor，告诉我版本、出口网卡及检查结果。
   保持 VPN、代理、防火墙和路由配置不变。若权限不足或无法确认直连，请说明原因。
4. 用第一行指定的地址替换下列命令中的 TARGET。
   在本机运行 cntrace --report --json TARGET。
   如果目标始终没有回应 ICMP，再运行一次 cntrace --tcp --port 443 --json TARGET。
5. 用中文按协议分别汇报实测结果，列出 AS 路径、线路判断依据、到达率、
   平均往返延迟、P95、抖动和丢包率。区分中间跳未回应和目标丢包。
   CN2 GIA 或 GT 只能标为推测，不能据此推断回程。步骤失败时给出报错，
   未测得的数据标为未知。
```

## 安装

```sh
brew install tenfyzhong/tap/cntrace
cntrace --doctor
cntrace example.com
```

有匹配的预编译包（bottle）时，Homebrew 会自动下载。也可以从 [GitHub Releases](https://github.com/tenfyzhong/cntrace/releases) 手动下载，按 `SHA256SUMS` 校验后再解压。Linux 版需要 glibc，Windows 版的可执行文件名为 `cntrace.exe`。

| 系统 | 探测条件 |
| --- | --- |
| macOS | 使用普通终端，电脑已连接 Wi-Fi 或以太网。 |
| Linux | 安装 `iproute2`。探测需要 `CAP_NET_RAW` 或 root 权限。确认安装来源可信后，可以用 `sudo cntrace example.com` 单次运行。 |
| Windows | 以管理员身份打开终端。防火墙规则可能影响 ICMP 回包。 |

### 命令行补全

Homebrew 安装 cntrace 时会一并安装 Bash、Zsh 和 Fish 补全。新开一个终端，输入 `cntrace --rep` 后按 Tab 补全为 `--report`。输入 `cntrace --lang zh-` 后按 Tab 可以查看语言选项。

如果终端没有加载 Homebrew 的补全目录，按下表配置。手动安装时，补全脚本位于压缩包的 `completions/` 目录。

| Shell | Homebrew 安装 | 手动安装 |
| --- | --- | --- |
| Bash | 在 Bash 启动文件里添加 `source "$(brew --prefix)/etc/bash_completion.d/cntrace"`。 | 用 `source` 加载解压后的 `cntrace.bash`。 |
| Zsh | 在 `autoload -Uz compinit && compinit` 之前添加 `fpath=("$(brew --prefix)/share/zsh/site-functions" $fpath)`。 | 把 `_cntrace` 存到 `$fpath` 中的目录，再运行 `compinit`。 |
| Fish | 将 Homebrew 的 `share` 目录加入 `XDG_DATA_DIRS`，或执行 `source "$(brew --prefix)/share/fish/vendor_completions.d/cntrace.fish"`。 | 把 `cntrace.fish` 存到 `~/.config/fish/completions/`。 |

## 追踪线路

```sh
cntrace 1.1.1.1
cntrace -6 2606:4700:4700::1111
cntrace -T -p 443 example.com
cntrace -U -p 33434 example.com
cntrace -r -q 30 example.com
cntrace --json example.com > trace.json
cntrace --lang zh-TW --help
```

快速追踪每跳输出一行。默认在同一跳发送 3 个 ICMP 探测包，每次探测的往返时间各占一列，超时在对应列显示 `*`，本机发送失败显示 `!`。IP 列显示按发送顺序找到的第一个回应地址。如果同一跳有其他地址回应，行末会标注探测序号和对应地址，例如 `#2` 表示第 2 次探测。每跳完成后立即刷新，再探测下一跳。收到目标回应后会完成当前跳的所有探测，然后输出一次线路和质量汇总。

用 `-q`（1–1000）设置每跳探测次数。`--json` 和 `--report`（`-r`）仍按完整路径探测，结束后一次输出结果，此时 `-q` 设置轮数，默认 3 轮，启用 `-r` 时默认 20 轮。用 `-m` 设置最大跳数（1–254，默认 30），`--timeout` 设置超时毫秒数（默认 1000）。域名优先尝试 IPv4，也可以用 `-4` 或 `-6` 限定地址族。TCP 和 UDP 默认分别使用 443 和 33434 端口。

**怎么看回程？** 在电脑上测 VPS，看到的是电脑到 VPS 的逐跳路径。即使 VPS 返回了 TCP 拒绝连接或 UDP 端口不可达，也只能确认探测包抵达了目标。若要查看回程，需要登录 VPS，再运行一次 cntrace，目标填电脑一侧可达的公网 IP。NAT 和防火墙可能让最后一跳无法回应。cntrace 每次只测一个指定目标，不内置远程控制或三网测试节点。

### 直连与 DNS

cntrace 检查内核路由，把探测和 DNS 套接字绑定到选定网卡和源地址，不使用 HTTP 或 SOCKS 代理。系统优先使用隧道时，工具会寻找可用的直连网卡。无法确定出口、指定网卡的路由检查失败或绑定失败时，探测会停止。工具不会改路由表或关闭 VPN。

```sh
cntrace --doctor -4
cntrace --doctor --interface en0 1.1.1.1
cntrace --interface en0 --dns 192.168.1.1 example.com
```

请将 `en0` 和 DNS 服务器地址换成实际值。Windows 可以使用网络适配器的显示名称。`--doctor` 检查本机权限、网卡和 DNS 设置。指定 IP 时还会检查到该 IP 的直连路由。诊断不会发送探测包，也无法保证 DNS 服务器会回应。

目标为域名时，cntrace 通过 53 端口向所选网卡的 DNS 服务器或 `--dns` 指定的服务器查询。直接输入 IP 会跳过 DNS。若本地 DNS 转发器或 `198.18.0.0/15` 范围内的合成地址导致解析失败，请指定直连可达的 DNS 服务器或使用真实 IP。

网卡绑定只能控制本机套接字。透明网关、系统包过滤规则和上游路由仍可能影响流量。虚拟机和容器只能看到自身的网络接口。

### 解读报告

每行显示跳数（TTL）、回应地址，以及能查到的 AS 号、网络名称和国家或地区。中间路由器可能限制或过滤 ICMP 回应。如果某一跳大量超时，后续各跳和目标却稳定回应，不能仅凭这一跳认定业务流量丢包。

快速追踪汇总时，把每跳的第 1 次探测组成第 1 条样本路径，第 2 次组成第 2 条，依此类推。每条样本路径按一轮计算统计数据和线路证据。网络路径展示回应最多的一条。

- **到达率**是收到目标回应的轮数除以实际发出过探测包的轮数。追踪完整跑完时，到达率也可能为零。
- **逐跳丢包率**是该 TTL 已发出却未收到回应的探测包占比。本机发送失败单独统计。延迟只计算收到的回应。
- **抖动**是相邻两次实测往返时间（RTT）之差的绝对值的平均数，单位为毫秒，至少需要两次回应。P95 使用最近秩法计算。
- **路径变化**表示同一 TTL 出现了不同的回应地址，可能与负载均衡有关。JSON 保留逐轮数据和统计结果，并用从 1 开始的 `[轮次, TTL]` 标记线路判断依据。

例如，`AS9808 → AS58807` 表示先观察到中国移动 CMNET，再观察到移动 CMIN2。其他常见标记包括联通 AS9929、电信 163（AS4134）和电信 CN2（AS4809）。

**如何区分 CN2 GIA 和 GT？** 两者共用 AS4809。cntrace 会排除标记为到达目标的回应。至少两轮 IPv4 探测要分别满足同一等级的条件。每轮都要在骨干段或相邻的境外上游观察到中国大陆与境外网络之间的切换，且用于判断的骨干地址不能重复。

| 结果 | 每轮需要的骨干段证据 |
| --- | --- |
| 疑似 CN2 GIA | `59.43.0.0/16` 内连续出现至少 3 个不同的 CN2 骨干地址。 |
| 疑似 CN2 GT | 中国大陆的 163 骨干地址在 `202.97.0.0/18` 或 `202.97.64.0/19` 内连续出现至少 2 跳，紧邻至少 2 跳 CN2。 |
| 等级未知 | 只有 AS4809 记录、完整片段不足或证据互相矛盾。 |

缺跳会打断连续片段，不能用其他轮次的数据补齐。AS 号和地址前缀冲突时也会保留未知。地理位置数据可能不准确，多轮出现相同特征也无法证明运营商实际出售的服务等级。

### 语言和离线数据库

使用 `--lang en`、`--lang zh-CN` 或 `--lang zh-TW` 手动选择语言。自动检测依次检查 `LC_ALL`、`LC_MESSAGES`、`LANGUAGE` 和 `LANG`，均未设置时跟随系统语言。中文环境优先使用 `Hans`（简体）或 `Hant`（繁体）标记。没有字形标记时，台湾、香港、澳门的中文环境使用繁体中文，其他中文环境使用简体中文。其他语言使用英文。JSON 字段和标识符不随界面语言变化。可设置 `NO_COLOR` 或使用 `--no-color` 关闭颜色。

程序内置 [DB-IP](https://db-ip.com) ASN Lite 和 Country Lite。逐跳 IP 的归属查询在本机完成。使用 `--asn-db` 和 `--country-db` 可以替换为兼容的 MMDB 文件或 gzip 压缩的 MMDB 文件。每个库解压后最多 128 MiB。详见[数据来源和校验值](https://github.com/tenfyzhong/cntrace/blob/main/data/README.md)。

[参与开发](https://github.com/tenfyzhong/cntrace/blob/main/CONTRIBUTING.md) · [许可证](LICENSE) · [第三方声明](THIRD_PARTY.md)
