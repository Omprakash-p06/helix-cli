//! `HELIX_UI_MODE=web` handler: hand the shared services to the axum server.

use agent_rs::server;

use crate::app::App;

pub async fn run(app: App) {
    server::start_web_server(
        app.app_config,
        app.persona,
        app.generated_grammar,
        app.tools_payload,
        app.server_flavor,
        app.audit_store,
        app.registry,
        app.tool_runtime,
        app.token_counter,
        app.routing_classifier,
        app.hardware_capabilities,
    )
    .await;
}
