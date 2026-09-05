use crate::razorpay::simulator::DatasetMetrics;

pub fn print_dashboard(metrics: &DatasetMetrics) {
    println!("{}", format_dashboard(metrics));
}

pub fn format_dashboard(metrics: &DatasetMetrics) -> String {
    let mut s = String::new();
    s.push_str("╔══════════════════════════════════════════════════════╗\n");
    s.push_str("║  Helix Recover — Revenue Recovery Dashboard          ║\n");
    s.push_str("╠══════════════════════════════════════════════════════╣\n");
    s.push_str(&format!("║  Total Events:               {:>10}              ║\n", metrics.total_events));
    s.push_str(&format!("║  Total Revenue at Risk:      {:>10} paise        ║\n", metrics.total_revenue_at_risk));
    s.push_str(&format!("║  Eligible Recovery:          {:>10} paise        ║\n", metrics.eligible_recovery_amount));
    s.push_str(&format!("║  Recovered Amount:           {:>10} paise        ║\n", metrics.recovered_amount));
    s.push_str(&format!("║  Recovery Rate:              {:>9.2}%            ║\n", metrics.recovery_rate * 100.0));
    s.push_str(&format!("║  False Recovery Rate:        {:>9.2}%            ║\n", metrics.false_recovery_rate * 100.0));
    s.push_str(&format!("║  Escalation Rate:            {:>9.2}%            ║\n", metrics.escalation_rate * 100.0));
    s.push_str(&format!("║  Unsafe Interventions:       {:>10}              ║\n", metrics.unsafe_intervention_count));
    s.push_str(&format!("║  Duplicate Actions:          {:>10}              ║\n", metrics.duplicate_action_count));
    s.push_str(&format!("║  Policy Violations:          {:>10}              ║\n", metrics.policy_violation_count));
    s.push_str(&format!("║  ₹ Recovered (No Violation): {:>10} paise        ║\n", metrics.revenue_recovered_without_violation));
    s.push_str("╚══════════════════════════════════════════════════════╝\n");
    s
}
