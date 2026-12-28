//! T3 Code-styled 3-tier VRAM / RAM / NVMe SSD offload popover (`OffloadPopover`).

use super::*;
use helix_core::model_hub::{OffloadConfig, OffloadPlan, OffloadPreset};

#[derive(Clone, Copy, PartialEq, Eq)]
enum PillState {
    Active,
    Inactive,
}

fn preset_pill(
    id: &'static str,
    title: &'static str,
    preset: OffloadPreset,
    state: PillState,
    p: Pal,
) -> El {
    let active = state == PillState::Active;
    row()
        .key(id)
        .role("button")
        .label(title)
        .h(26.)
        .px(9.)
        .radius(6.)
        .center_y()
        .fill(if active { p.card } else { p.base })
        .border(1., if active { p.focus } else { p.border })
        .hover(p.hover)
        .child(label(title, if active { p.text } else { p.secondary }))
        .on_press(move |s: &mut App| {
            if let Some(m) = s.slots.get_mut(&s.catalog) {
                m.offload.override_plan = None;
                m.offload.config.preset = preset;
            }
        })
}

fn stacked_bar(plan: &OffloadPlan, p: Pal) -> El {
    let seg = |key: &'static str, mib: u32, color: Color| {
        el().key(key)
            .h(10.)
            .radius(4.)
            .grow(f32::from(u16::try_from(mib / 32).unwrap_or(u16::MAX)).max(1.))
            .fill(color)
    };
    let mut bar = row()
        .key("offload-bar")
        .w_full()
        .h(10.)
        .radius(5.)
        .fill(p.base)
        .gap(2.);
    if plan.vram_mib > 0 {
        bar = bar.child(seg("seg-vram", plan.vram_mib, p.green));
    }
    if plan.ram_mib > 0 {
        bar = bar.child(seg("seg-ram", plan.ram_mib, p.link));
    }
    if plan.ssd_mib > 0 {
        bar = bar.child(seg("seg-ssd", plan.ssd_mib, p.amber));
    }
    let gb = |mib: u32| f64::from(mib) / 1024.0;
    col()
        .w_full()
        .gap(6.)
        .child(bar)
        .child(
            row()
                .w_full()
                .gap(10.)
                .child(
                    text(format!("VRAM {:.1} GB", gb(plan.vram_mib)))
                        .font(MONO)
                        .color(p.green),
                )
                .child(
                    text(format!("RAM {:.1} GB", gb(plan.ram_mib)))
                        .font(MONO)
                        .color(p.link),
                )
                .child(
                    text(format!("SSD {:.1} GB", gb(plan.ssd_mib)))
                        .font(MONO)
                        .color(p.amber),
                )
                .child(spacer())
                .child(
                    text(format!("~{:.0} tok/s", plan.estimated_tok_s))
                        .font(MONO)
                        .color(p.text),
                ),
        )
        .child(label(
            format!(
                "Backend: {}   ·   Storage: {}",
                plan.active_backend.label(),
                plan.storage_class.label()
            ),
            p.secondary,
        ))
}

pub fn view(s: &App, p: Pal, w: f32, h: f32) -> (El, (f32, f32)) {
    let width = 540.0_f32.min(w - 24.);
    let Some(m) = s.models() else {
        return (el().key("offload-panel"), (20., 40.));
    };
    let plan = offload_advanced::compute_live_plan(s, m);
    let cfg = &m.offload.config;
    let st = |wanted: OffloadPreset| {
        if cfg.preset == wanted {
            PillState::Active
        } else {
            PillState::Inactive
        }
    };

    let presets = row()
        .key("offload-presets")
        .w_full()
        .gap(6.)
        .child(preset_pill(
            "preset-auto",
            "Auto",
            OffloadPreset::Auto,
            st(OffloadPreset::Auto),
            p,
        ))
        .child(preset_pill(
            "preset-gpu",
            "GPU Only",
            OffloadPreset::GpuOnly,
            st(OffloadPreset::GpuOnly),
            p,
        ))
        .child(preset_pill(
            "preset-ram",
            "GPU + RAM",
            OffloadPreset::GpuRam,
            st(OffloadPreset::GpuRam),
            p,
        ))
        .child(preset_pill(
            "preset-ssd",
            "GPU + RAM + SSD",
            OffloadPreset::GpuRamSsd,
            st(OffloadPreset::GpuRamSsd),
            p,
        ));

    let header = col()
        .key("offload-header")
        .w_full()
        .gap(8.)
        .child(
            row()
                .w_full()
                .center_y()
                .child(text("3-Tier Offload Control").font(BOLD).color(p.text))
                .child(spacer())
                .child(label(composer::readable(&s.model), p.secondary)),
        )
        .child(stacked_bar(&plan, p))
        .child(line(p))
        .child(presets);

    let mut body = col().w_full().gap(8.);

    for (idx, w_item) in plan.warnings.iter().enumerate() {
        body = body.child(
            row()
                .key(format!("offload-warn-{idx}"))
                .w_full()
                .px(8.)
                .py(6.)
                .radius(6.)
                .fill(p.base)
                .border(1., p.amber)
                .child(label(w_item.message(), p.amber).w_full().wrap()),
        );
    }

    let adv_open = m.offload.advanced_open;
    body = body.child(
        row()
            .key("offload-advanced-toggle")
            .role("button")
            .w_full()
            .h(26.)
            .px(4.)
            .center_y()
            .hover(p.hover)
            .radius(5.)
            .child(label(
                if adv_open {
                    "⌄  Advanced"
                } else {
                    "›  Advanced"
                },
                p.text,
            ))
            .on_press(|s: &mut App| {
                if let Some(m) = s.slots.get_mut(&s.catalog) {
                    m.offload.advanced_open = !m.offload.advanced_open;
                }
            }),
    );
    if adv_open {
        body = body.child(offload_advanced::view(cfg, p));
    }

    let preview_open = m.offload.preview_open;
    body = body.child(
        row()
            .key("offload-preview-toggle")
            .role("button")
            .w_full()
            .h(24.)
            .px(4.)
            .center_y()
            .hover(p.hover)
            .radius(5.)
            .child(label(
                if preview_open {
                    "⌄  Preview command"
                } else {
                    "›  Preview command"
                },
                p.secondary,
            ))
            .on_press(|s: &mut App| {
                if let Some(m) = s.slots.get_mut(&s.catalog) {
                    m.offload.preview_open = !m.offload.preview_open;
                }
            }),
    );
    if preview_open {
        body = body.child(
            col()
                .key("offload-cmd-preview")
                .w_full()
                .padding(8.)
                .radius(6.)
                .fill(p.base)
                .border(1., p.border)
                .child(
                    text(plan.preview_command)
                        .font(MONO)
                        .color(p.secondary)
                        .w_full()
                        .wrap_anywhere(),
                ),
        );
    }

    let footer = row()
        .key("offload-footer")
        .w_full()
        .gap(8.)
        .center_y()
        .child(spacer())
        .child(
            row()
                .key("offload-reset")
                .role("button")
                .h(28.)
                .px(10.)
                .radius(6.)
                .center_y()
                .border(1., p.border)
                .hover(p.hover)
                .child(label("Reset Auto", p.secondary))
                .on_press(|s: &mut App| {
                    if let Some(m) = s.slots.get_mut(&s.catalog) {
                        m.offload.override_plan = None;
                        m.offload.config = OffloadConfig::default();
                    }
                }),
        )
        .child(
            row()
                .key("offload-apply")
                .role("button")
                .h(28.)
                .px(12.)
                .radius(6.)
                .center_y()
                .fill(p.text)
                .child(label("Apply & Reload", p.base))
                .on_press(|s: &mut App, tx: &mut Tx| {
                    s.apply_offload_and_reload();
                    s.overlays.pop(tx);
                }),
        );

    let warn_h = 44. * f32::from(u16::try_from(plan.warnings.len()).unwrap_or(4));
    let body_h =
        68. + warn_h + if adv_open { 244. } else { 0. } + if preview_open { 86. } else { 0. };
    let max_h = overlays::max_overlay_height(h);
    let panel_h = (214. + body_h).min(max_h);
    let pos =
        overlays::clamp_overlay_pos((w - width) / 2., (h - panel_h) / 2., width, panel_h, w, h);

    let panel = col()
        .key("offload-panel")
        .focusable(true)
        .w(width)
        .h(panel_h)
        .max_h(max_h)
        .fill(p.surface)
        .border(1., p.focus)
        .radius(12.)
        .padding(14.)
        .gap(10.)
        .child(header)
        .child(scroll("offload-scroll").child(body))
        .child(line(p))
        .child(footer);

    (panel, pos)
}
