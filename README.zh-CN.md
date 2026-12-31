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

Homebrew 会自动下载适配当前系统的预编译包（bottle）。也可以从 [GitHub Releases](https://github.com/tenfyzhong/cntrace/releases) 手动下载，按 `SHA256SUMS` 校验后再解压。Linux 版需要 glibc，Windows 版的可执行文件名为 `cntrace.exe`。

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

快速追踪默认用 ICMP 测 3 轮，每轮最多 30 跳。报告模式（`-r`）默认测 20 轮。用 `-q` 指定轮数（1–1000），`-m` 设置最大跳数（1–254），`--timeout` 设置超时毫秒数（默认 1000）。域名优先尝试 IPv4，也可以用 `-4` 或 `-6` 限定地址族。TCP 和 UDP 默认分别使用 443 和 33434 端口。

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

- **到达率**是收到目标回应的轮数除以实际发出过探测包的轮数。追踪完整跑完时，到达率也可能为零。
- **逐跳丢包率**是该 TTL 已发出却未收到回应的探测包占比。本机发送失败单独统计。延迟只计算收到的回应。
- **抖动**是相邻两次实测往返时间（RTT）之差的绝对值的平均数，单位为毫秒，至少需要两次回应。P95 使用最近秩法计算。
- **路径变化**表示同一 TTL 出现了不同的回应地址，可能与负载均衡有关。JSON 保留逐轮数据和统计结果，并用从 1 开始的 `[轮次, TTL]` 标记线路判断依据。

例如，`AS9808 → AS58807` 表示先观察到中国移动 CMNET，再观察到移动 CMIN2。其他常见标记包括联通 AS9929、电信 163（AS4134）和电信 CN2（AS4809）。

**如何区分 CN2 GIA 和 GT？** 两者共用 AS4809。cntrace 排除目标地址，根据 IPv4 逐跳记录推测线路等级。无论从哪一端发起，至少两轮都要在骨干段或相邻的境外上游观察到一致的中国大陆与境外边界，并且每轮都要满足相应条件。

| 结果 | 每轮需要的骨干段证据 |
| --- | --- |
| 疑似 CN2 GIA | `59.43.0.0/16` 内连续出现至少 3 个不同的 CN2 骨干地址。 |
| 疑似 CN2 GT | 中国大陆的 163 骨干地址在 `202.97.0.0/18` 或 `202.97.64.0/19` 内连续出现至少 2 跳，紧邻至少 2 跳 CN2。 |
| 等级未知 | 只有 AS4809 记录、完整片段不足或证据互相矛盾。 |

缺跳会打断连续片段，不能用其他轮次的数据补齐。AS 号和地址前缀冲突时也会保留未知。地理位置数据可能不准确，多轮出现相同特征也无法证明运营商实际出售的服务等级。

### 语言和离线数据库

使用 `--lang en`、`--lang zh-CN` 或 `--lang zh-TW` 手动选择语言。自动检测依次检查 `LC_ALL`、`LC_MESSAGES`、`LANGUAGE` 和 `LANG`，均未设置时跟随系统语言。繁体字标记 Hant 以及台湾、香港、澳门的中文环境使用繁体中文，其他中文环境使用简体中文，其他语言使用英文。JSON 字段和标识符不随界面语言变化。可设置 `NO_COLOR` 或使用 `--no-color` 关闭颜色。

程序内置 [DB-IP](https://db-ip.com) ASN Lite 和 Country Lite。逐跳 IP 的归属查询在本机完成。使用 `--asn-db` 和 `--country-db` 可以替换为兼容的 MMDB 文件或 gzip 压缩的 MMDB 文件。每个库解压后最多 128 MiB。详见[数据来源和校验值](data/README.md)。

## 构建与测试

需要稳定版 Rust、Clippy、rustfmt、Make 和 Python 3.11 或更新版本。

```sh
make build
make check
make package
```

可执行文件在 `target/release`，压缩包在 `dist`。修改命令行参数后，运行 `cargo run --locked --example generate_completions` 重新生成三个补全脚本。Rust 测试会检查脚本与命令定义是否一致。安装 Bash、Zsh、Fish 和 Python 3 后，运行 `bash tests/completions.sh` 实测交互式补全。

[内置探测引擎的测试](vendor/trippy-core/VENDOR.md)需要单独运行。Linux CI 使用调试版程序、iproute2、dnsmasq 和 tcpdump 运行 `sudo bash tests/egress.sh`，在存在竞争隧道路由的隔离网络命名空间里抓包验证 IPv4 与 IPv6 出口。

## 发布

主分支要求 **CI Gate** 通过，覆盖 6 个平台的原生测试、格式检查、Clippy、打包和 Linux 出口测试。合入版本变更并通过主分支 CI 后，登录 GitHub CLI，在干净且已同步的 main 分支上执行以下命令。

```sh
make release-check VERSION=0.1.0
make release VERSION=0.1.0
```

附注标签要与 Cargo.toml 版本一致。GitHub Actions 会重跑 CI，构建 6 个压缩包、原生 Homebrew bottles、bottle 清单和校验文件。发布前会核对草稿中各项资产的摘要。Homebrew 工作流会向 [tenfyzhong/homebrew-tap](https://github.com/tenfyzhong/homebrew-tap) 提交带签署信息的 PR，等待检查通过后自动合并。

将仅限该 tap 仓库的细粒度令牌配置为仓库密钥 `HOMEBREW_TAP_TOKEN`，授予 Contents 和 Pull requests 读写权限。如需重试更新 tap，在 **Publish to Homebrew** 工作流中填入已有的发布标签。

如果在正式发布前打包失败，先在 main 修复打包流程，再从 main 运行 **Release** 并指定原标签。工作流会确认标签属于 main 的历史记录，测试并编译该标签对应的原始提交。Homebrew 使用标签源码包构建，更新的工作流只负责打包。由于 Homebrew 已不再提供 Intel Mac 上的全部 Rust 构建依赖，Intel 运行器使用预装的原生 Rust，检查该配方只有 Rust 一个依赖并验证编译器架构，同时测试源码构建和安装后的 bottle。

cntrace 采用 [MIT 许可证](LICENSE)。内置数据库、Trippy 和其他依赖的许可及署名见[第三方声明](THIRD_PARTY.md)。
