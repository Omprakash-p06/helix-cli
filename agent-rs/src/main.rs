#![deny(dead_code, unused_imports, unused_variables)]

mod app;
mod cli;
mod commands;
mod runtime_client;

use clap::Parser;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    app::run(cli::Cli::parse()).await
}
