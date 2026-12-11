//! `--audit-query` handler: print recent audit events and chain status.

use helix_core::audit::AuditStore;

pub fn run(store: &AuditStore) -> Result<(), Box<dyn std::error::Error>> {
    let events = store.query_events(None, None, None, None, None, None)?;
    println!("\n--- Helix Audit Log (Last 50 events) ---");
    let start_idx = events.len().saturating_sub(50);
    for event in &events[start_idx..] {
        let dt = chrono::DateTime::from_timestamp(event.timestamp, 0).unwrap_or_default();
        println!(
            "[{}] actor={:<5} path={:<8} type={:<10} tool={:<20} decision={:<18} outcome={:<10}",
            dt.format("%Y-%m-%d %H:%M:%S"),
            event.actor,
            event.path,
            event.event_type,
            event.tool_name,
            event.decision.as_deref().unwrap_or("-"),
            event.outcome.as_deref().unwrap_or("-")
        );
    }
    println!("--- End of Log ---");
    let chain_ok = store.verify_chain()?;
    println!(
        "Tamper-evidence chain status: {}",
        if chain_ok {
            "VALID [✓]"
        } else {
            "INVALID [!]"
        }
    );
    Ok(())
}
