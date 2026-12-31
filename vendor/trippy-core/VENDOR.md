# Vendored Trippy core

This source is based on the published [trippy-core 0.13.0](https://crates.io/crates/trippy-core/0.13.0) crate. The crate archive SHA-256 is `dddf03559eb5ebdf1bc7d5ffc7591dfab5793a2cbbf4f0f720bfcf60fafaa82c`. The [upstream license](https://github.com/fujiapple852/trippy/blob/0.13.0/LICENSE) is included in this directory.

The local patch adds interface binding for the probe sockets and exports the same socket operation for DNS. It also adds `Tracer::run_with_probes` to deliver probe statuses in send order as replies arrive. An unanswered probe holds back later replies until it receives a reply or the round ends.

Upstream library unit tests and their fixtures are retained. The standalone manifest excludes the upstream TUN simulator, its fixtures and binary, and simulator-only development dependencies.

Run the vendor library tests with `cargo test --manifest-path vendor/trippy-core/Cargo.toml --lib`.
