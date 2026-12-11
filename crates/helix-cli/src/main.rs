#![deny(dead_code, unused_imports, unused_variables)]

use clap::Parser;
use helix_cli::{app, cli};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    app::run(cli::Cli::parse()).await
}
