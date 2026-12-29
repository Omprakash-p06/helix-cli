//! ModelTray rows, live `Hugging Face Results` section, progress/cancel, and error banner.

use super::*;
use helix_core::model_hub::inventory::ModelRow;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RowSource {
    Local(usize),
    Remote(usize),
}

pub(super) fn error_banner(m: &Models, p: Pal) -> Option<El> {
    let msg = if !m.error.is_empty() {
        m.error.as_str()
    } else if !m.remote.error.is_empty() {
        m.remote.error.as_str()
    } else {
        return None;
    };
    Some(
        row()
            .key("tray-error")
            .w_full()
            .px(8.)
            .py(6.)
            .radius(6.)
            .fill(p.base)
            .border(1., p.red)
            .gap(8.)
            .center_y()
            .child(label(msg.to_owned(), p.red).grow(1.).shrink().wrap())
            .child(
                row()
                    .key("dismiss-tray-error")
                    .role("button")
                    .label("Dismiss error")
                    .h(22.)
                    .px(6.)
                    .radius(4.)
                    .center_y()
                    .hover(p.hover)
                    .child(label("×", p.secondary))
                    .on_press(|s: &mut App| s.dismiss_model_error()),
            ),
    )
}

fn render_model_row(r: &ModelRow, m: &Models, source: RowSource, p: Pal) -> El {
    let pulling_this = m
        .active_pull
        .as_ref()
        .is_some_and(|ap| ap.repo_id.eq_ignore_ascii_case(&r.name));
    let confirming_delete = m
        .confirm_delete
        .as_deref()
        .is_some_and(|n| n.eq_ignore_ascii_case(&r.name));
    let can_delete =
        matches!(source, RowSource::Local(_)) && r.local_path.is_some() && !pulling_this;
    let low = r.action == "Low Disk";
    let disabled = !pulling_this && !confirming_delete && (low || m.busy.is_some());
    let subtitle = if pulling_this {
        m.active_pull
            .as_ref()
            .map(PullStatus::label)
            .unwrap_or_else(|| "Downloading…".into())
    } else if confirming_delete {
        format!("Remove local file ({:.1} GB) from disk?", r.size)
    } else {
        match &r.arch_badge {
            Some(badge) => format!(
                "{:.1} GB · {} · {} · {:.0} tok/s",
                r.size, r.fit, badge, r.speed
            ),
            None => format!("{:.1} GB · {} · {:.0} tok/s", r.size, r.fit, r.speed),
        }
    };
    let key = match source {
        RowSource::Local(i) => format!("model-{i}"),
        RowSource::Remote(i) => format!("hf-model-{i}"),
    };
    let action_el = if pulling_this {
        row()
            .key(format!("{key}-cancel"))
            .role("button")
            .label("Cancel download")
            .h(24.)
            .px(8.)
            .radius(5.)
            .center_y()
            .border(1., p.red)
            .hover(p.hover)
            .child(label("Cancel", p.red))
            .on_press(|s: &mut App| s.cancel_model_pull())
    } else if let RowSource::Local(i) = source
        && confirming_delete
    {
        row()
            .gap(6.)
            .center_y()
            .child(
                row()
                    .key(format!("{key}-confirm-del"))
                    .role("button")
                    .label("Confirm delete model")
                    .h(24.)
                    .px(8.)
                    .radius(5.)
                    .center_y()
                    .border(1., p.red)
                    .hover(p.hover)
                    .child(label("Delete?", p.red))
                    .on_press(move |s: &mut App| s.confirm_delete_model(i)),
            )
            .child(
                row()
                    .key(format!("{key}-cancel-del"))
                    .role("button")
                    .label("Keep model")
                    .h(24.)
                    .px(7.)
                    .radius(5.)
                    .center_y()
                    .border(1., p.border)
                    .hover(p.hover)
                    .child(label("Keep", p.secondary))
                    .on_press(|s: &mut App| s.cancel_delete_model()),
            )
    } else if let RowSource::Local(i) = source
        && can_delete
    {
        let busy = m.busy.is_some();
        row()
            .gap(6.)
            .center_y()
            .child(
                row()
                    .key(format!("{key}-use"))
                    .role("button")
                    .label(format!("Use {}", r.name))
                    .disabled(busy)
                    .h(24.)
                    .px(8.)
                    .radius(5.)
                    .center_y()
                    .fill(p.card)
                    .hover(p.hover)
                    .child(label(r.action, p.text))
                    .on_press(move |s: &mut App| {
                        if !busy {
                            s.select_model(i);
                        }
                    }),
            )
            .child(
                row()
                    .key(format!("{key}-del"))
                    .role("button")
                    .label(format!("Delete {}", r.name))
                    .disabled(busy)
                    .h(24.)
                    .px(7.)
                    .radius(5.)
                    .center_y()
                    .border(1., p.border)
                    .hover(p.hover)
                    .child(label("Delete", p.secondary))
                    .on_press(move |s: &mut App| {
                        if !busy {
                            s.arm_delete_model(i);
                        }
                    }),
            )
    } else {
        label(r.action, if low { p.red } else { p.text })
    };

    let mut info = col()
        .w(0.)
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
        .child(
            label(
                subtitle,
                if pulling_this {
                    p.link
                } else if confirming_delete {
                    p.amber
                } else {
                    p.secondary
                },
            )
            .w_full()
            .truncate_fade(),
        );
    if can_delete
        && !confirming_delete
        && !disabled
        && let RowSource::Local(i) = source
    {
        info = info.on_press(move |s: &mut App| s.select_model(i));
    }

    let mut item = row()
        .key(key)
        .label(r.name.to_owned())
        .role("button")
        .disabled(disabled)
        .h(48.)
        .px(8.)
        .w_full()
        .gap(8.)
        .center_y()
        .radius(6.)
        .hover(p.hover)
        .child(info)
        .child(action_el);

    if !can_delete && !pulling_this && !confirming_delete && !disabled {
        item = match source {
            RowSource::Local(i) => item.on_press(move |s: &mut App| s.select_model(i)),
            RowSource::Remote(i) => item.on_press(move |s: &mut App| s.pull_remote_row(i)),
        };
    }
    item
}

pub(super) fn build_rows_section(s: &App, m: &Models, p: Pal) -> (El, Option<El>) {
    let raw_query = s.filters.models.text.trim().to_owned();
    let query = raw_query.to_lowercase();
    let mut local_list = col()
        .w_full()
        .growth(rune::GrowthSpec::default())
        .key("model-rows")
        .virtualize(48.);
    let mut local_count = 0usize;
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
        local_count += 1;
        local_list = local_list.child(render_model_row(r, m, RowSource::Local(i), p));
    }

    let mut stack = col().w_full().gap(6.);
    if local_count > 0 {
        stack = stack.child(local_list);
    }

    let show_remote = m.remote.in_flight.is_some()
        || !m.remote.results.is_empty()
        || (raw_query.len() >= 2 && !helix_core::network::offline());
    if show_remote {
        let header_row = row()
            .key("hf-results-head")
            .w_full()
            .center_y()
            .gap(6.)
            .child(label("Hugging Face Results", p.muted))
            .child(spacer());
        let header_row = if m.remote.in_flight.is_some() {
            header_row
                .child(label("Searching Hugging Face…", p.secondary).key("hf-searching-spinner"))
        } else {
            header_row
        };
        stack = stack.child(line(p)).child(header_row);
        for (i, r) in m.remote.results.iter().enumerate() {
            stack = stack.child(render_model_row(r, m, RowSource::Remote(i), p));
        }
        if m.remote.in_flight.is_none() && m.remote.results.is_empty() && m.remote.error.is_empty()
        {
            stack = stack.child(label("No remote GGUF matches found", p.muted));
        }
    }

    let looks_like_repo =
        raw_query.contains('/') && !raw_query.contains(' ') && raw_query.split('/').count() == 2;
    let custom_pull = if looks_like_repo && local_count == 0 && m.remote.results.is_empty() {
        let spec = raw_query;
        let disabled = m.busy.is_some();
        Some(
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
        )
    } else if local_count == 0 && !show_remote {
        Some(label("No matching models", p.secondary))
    } else {
        None
    };

    (scroll("ranked").child(stack), custom_pull)
}
