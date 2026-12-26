//! Anchored `ModelTray` overlay view with tabs, live HF sync, local servers, and custom repo pull.

use super::*;

fn model_tab(id: &'static str, title: &'static str, tab: ModelTab, active: ModelTab, p: Pal) -> El {
    let selected = tab == active;
    row()
        .key(id)
        .role("button")
        .label(title)
        .h(24.)
        .px(8.)
        .radius(5.)
        .center_y()
        .fill(if selected { p.card } else { p.surface })
        .hover(p.hover)
        .child(label(title, if selected { p.text } else { p.secondary }))
        .on_press(move |s: &mut App| {
            if let Some(m) = s.slots.get_mut(&s.catalog) {
                m.tab = tab;
            }
        })
}

pub fn view(
    s: &App,
    p: Pal,
    w: f32,
    h: f32,
    rw: f32,
    mut panel: El,
    width: f32,
) -> (El, (f32, f32)) {
    let rows = s.models().map_or(0, |m| m.rows.len().min(6));
    let extra = s.models().map_or(0, |m| {
        let servers = if m.local_models.is_empty() {
            m.endpoints.len()
        } else {
            m.local_models.len().min(4) + 2
        };
        servers + usize::from(m.busy.is_some()) + usize::from(!m.error.is_empty())
    });
    let max_h = overlays::max_overlay_height(h);
    let desired_h = 96.
        + 48. * f32::from(u16::try_from(rows.max(1)).unwrap_or(6))
        + 24. * f32::from(u16::try_from(extra).unwrap_or(1));
    let panel_h = desired_h.clamp(180., max_h);
    let pos = overlays::clamp_overlay_pos(
        w - rw - width - 20.,
        h - 125. - panel_h,
        width,
        panel_h,
        w,
        h,
    );
    let active_tab = s.models().map_or(ModelTab::Recommended, |m| m.tab);
    let synced_text = s
        .models()
        .and_then(|m| m.synced_label.as_deref())
        .unwrap_or_default()
        .to_owned();
    let mut tab_bar = row()
        .w_full()
        .center_y()
        .gap(4.)
        .child(model_tab(
            "tab-rec",
            "Recommended",
            ModelTab::Recommended,
            active_tab,
            p,
        ))
        .child(model_tab(
            "tab-trend",
            "Trending",
            ModelTab::Trending,
            active_tab,
            p,
        ))
        .child(model_tab(
            "tab-inst",
            "Installed",
            ModelTab::Installed,
            active_tab,
            p,
        ))
        .child(spacer())
        .child(
            row()
                .key("open-offload-from-tray")
                .role("button")
                .label("Configure offload")
                .h(24.)
                .px(8.)
                .radius(5.)
                .center_y()
                .hover(p.hover)
                .child(label("Offload", p.secondary))
                .on_press(|s: &mut App, tx: &mut Tx| {
                    s.command(Action::Offload, tx);
                }),
        );
    if !synced_text.is_empty() {
        tab_bar = tab_bar.child(label(synced_text, p.muted).key("synced-age"));
    }
    let tab_bar = tab_bar.child(
        row()
            .key("sync-models")
            .role("button")
            .label("Sync Hugging Face Hub")
            .h(24.)
            .px(8.)
            .radius(5.)
            .center_y()
            .hover(p.hover)
            .child(label("↻ Sync", p.secondary))
            .on_press(|s: &mut App| s.sync_hub_models()),
    );
    panel = panel.h(panel_h).max_h(max_h).child(tab_bar).child(
        text_input(&s.filters.models, BODY)
            .key("filter")
            .label("Filter models")
            .placeholder("Search models or paste org/repo[:quant]", p.muted)
            .color(p.text)
            .w_full()
            .h(30.)
            .on_edit(|s: &mut App| &mut s.filters.models),
    );
    if let Some(m) = s.models() {
        if !m.local_models.is_empty() {
            panel = panel.child(label("Active / Local Servers", p.muted).key("local-servers-head"));
            for (i, lm) in m.local_models.iter().take(4).enumerate() {
                let endpoint = lm.endpoint.to_owned();
                let model_id = lm.model_id.to_owned();
                panel = panel.child(
                    row()
                        .key(format!("local-server-{i}"))
                        .role("button")
                        .w_full()
                        .h(24.)
                        .px(6.)
                        .radius(5.)
                        .center_y()
                        .hover(p.hover)
                        .gap(6.)
                        .child(text("●").font(SMALL).color(p.green))
                        .child(
                            label(
                                format!(
                                    "{} · {}",
                                    lm.server_name,
                                    composer::readable(&lm.model_id)
                                ),
                                p.text,
                            )
                            .grow(1.)
                            .shrink()
                            .truncate_fade(),
                        )
                        .child(label(
                            lm.endpoint.trim_start_matches("http://").to_owned(),
                            p.muted,
                        ))
                        .on_press(move |s: &mut App, tx: &mut Tx| {
                            s.endpoint = endpoint.to_owned();
                            *s.status = RuntimeStatus::Ready(0.);
                            *s.model = model_id.to_owned();
                            s.overlays.pop(tx);
                        }),
                );
            }
        } else {
            for (i, url) in m.endpoints.iter().enumerate() {
                let u = url.to_owned();
                panel = panel.child(
                    label(format!("●   {url}"), p.secondary)
                        .role("button")
                        .key(format!("endpoint-{i}"))
                        .on_press(move |s: &mut App, tx: &mut Tx| {
                            s.endpoint = u.to_owned();
                            *s.status = RuntimeStatus::Ready(0.);
                            *s.model = "local".into();
                            s.overlays.pop(tx);
                        }),
                );
            }
        }
        if let Some(job) = &m.busy {
            panel = panel.child(label(job.to_owned(), p.secondary));
        }
        if !m.error.is_empty() {
            panel = panel.child(label(m.error.to_owned(), p.red).wrap());
        }
        let raw_query = s.filters.models.text.trim().to_owned();
        let query = raw_query.to_lowercase();
        let mut list = col()
            .w_full()
            .growth(rune::GrowthSpec::default())
            .key("model-rows")
            .virtualize(48.);
        let mut count = 0;
        for (i, r) in m.rows.iter().enumerate().filter(|(_, r)| {
            let tab_match = match m.tab {
                ModelTab::Recommended => true,
                ModelTab::Trending => r.trending,
                ModelTab::Installed => r.local_path.is_some() || r.action == "Use",
            };
            tab_match
                && format!(
                    "{} {} {} {}",
                    r.name,
                    r.quant,
                    r.fit,
                    r.arch_badge.as_deref().unwrap_or_default()
                )
                .to_lowercase()
                .contains(&query)
        }) {
            count += 1;
            let low = r.action == "Low Disk";
            let muted = low || m.busy.is_some();
            let subtitle = match &r.arch_badge {
                Some(badge) => format!(
                    "{:.1} GB · {} · {} · {:.0} tok/s",
                    r.size, r.fit, badge, r.speed
                ),
                None => format!("{:.1} GB · {} · {:.0} tok/s", r.size, r.fit, r.speed),
            };
            list = list.child(
                row()
                    .key(format!("model-{i}"))
                    .label(r.name.to_owned())
                    .role("button")
                    .disabled(muted)
                    .h(48.)
                    .px(8.)
                    .w_full()
                    .center_y()
                    .radius(6.)
                    .hover(p.hover)
                    .child(
                        col()
                            .grow(1.)
                            .shrink()
                            .gap(3.)
                            .child(
                                text(format!("{} · {}", composer::readable(&r.name), r.quant))
                                    .font(BOLD)
                                    .color(p.text)
                                    .w_full()
                                    .truncate_fade(),
                            )
                            .child(label(subtitle, p.secondary).truncate_fade()),
                    )
                    .child(label(r.action, if low { p.red } else { p.text }))
                    .on_press(move |s: &mut App| {
                        if !muted {
                            s.select_model(i)
                        }
                    }),
            );
        }
        let looks_like_repo = raw_query.contains('/')
            && !raw_query.contains(' ')
            && raw_query.split('/').count() == 2;
        if looks_like_repo && count == 0 {
            let spec = raw_query;
            let disabled = m.busy.is_some();
            panel = panel.child(
                row()
                    .key("pull-custom-repo")
                    .role("button")
                    .disabled(disabled)
                    .w_full()
                    .h(36.)
                    .px(8.)
                    .radius(6.)
                    .center_y()
                    .fill(p.card)
                    .hover(p.hover)
                    .child(label(format!("Pull {spec}"), p.text))
                    .child(spacer())
                    .child(label("Hugging Face", p.link))
                    .on_press(move |s: &mut App| {
                        if !disabled {
                            s.pull_custom_repo(spec.clone());
                        }
                    }),
            );
        } else if count == 0 {
            panel = panel.child(label("No matching models", p.secondary));
        }
        panel = panel.child(line(p)).child(scroll("ranked").child(list));
    }
    (panel, pos)
}
