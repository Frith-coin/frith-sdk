//! The developer commands: make and use wallets, talk to a node, sign offline, run a network.
#![forbid(unsafe_code)]
#[tokio::main]
async fn main() -> std::process::ExitCode {
    frith_node::cli::tool().await
}
