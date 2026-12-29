use super::*;

pub(super) const OVERLAY_TOP_MIN: f32 = 48.;
pub(super) const OVERLAY_BOTTOM_MIN: f32 = 68.;

pub(super) fn max_overlay_height(viewport_h: f32) -> f32 {
    (viewport_h - OVERLAY_TOP_MIN - OVERLAY_BOTTOM_MIN).max(160.)
}

pub(super) fn clamp_overlay_pos(
    x: f32,
    y: f32,
    panel_w: f32,
    panel_h: f32,
    viewport_w: f32,
    viewport_h: f32,
) -> (f32, f32) {
    let max_x = (viewport_w - panel_w - 12.).max(12.);
    let max_y = (viewport_h - OVERLAY_BOTTOM_MIN - panel_h).max(OVERLAY_TOP_MIN);
    (x.clamp(12., max_x), y.clamp(OVERLAY_TOP_MIN, max_y))
}

pub fn view(s: &App, p: Pal, o: Overlay, w: f32, h: f32, rw: f32) -> El {
    let width = match o {
        Overlay::TelemetryPopover => 300.0_f32,
        Overlay::ModelTray => 520.0_f32,
        _ => 480.0_f32,
    }
    .min(w - 24.);
    let max_h = max_overlay_height(h);
    let mut panel = col()
        .key(o.focus().to_owned() + "-panel")
        .w(width)
        .max_h(max_h)
        .fill(p.surface)
        .border(1., p.focus)
        .radius(12.)
        .padding(12.)
        .gap(8.);
    let mut pos = clamp_overlay_pos((w - width) / 2., 65., width, max_h.min(360.), w, h);
    match o {
        Overlay::OffloadPopover => {
            let (offload_el, offload_pos) = offload_panel::view(s, p, w, h);
            panel = offload_el;
            pos = offload_pos;
        }
        Overlay::ModelTray => {
            let (tray_el, tray_pos) = model_tray::view(s, p, w, h, rw, panel, width);
            panel = tray_el;
            pos = tray_pos;
        }
        Overlay::TelemetryPopover => {
            let est_h = 230.0_f32.min(max_h);
            pos = clamp_overlay_pos(12., h - OVERLAY_BOTTOM_MIN - est_h, width, est_h, w, h);
            panel = panel
                .key("telemetry")
                .focusable(true)
                .child(text("Hardware").font(BOLD).color(p.text));
            if let Some(hw) = s.models().and_then(|m| m.hardware.as_ref()) {
                let d = &hw.hardware;
                for t in [
                    hw.available_vram_gb.map_or_else(
                        || format!("VRAM    {:.1} GB", d.vram_gb),
                        |free| format!("VRAM    {free:.1} GB free / {:.1} GB", d.vram_gb),
                    ),
                    format!(
                        "RAM     {:.1} GB free / {:.1} GB",
                        hw.available_ram_gb, d.ram_gb
                    ),
                    format!("Disk    {:.1} GB free", d.free_disk_gb),
                    format!("Power   {}", if d.on_battery { "Battery" } else { "AC" }),
                ] {
                    panel = panel.child(text(t).font(MONO).color(p.secondary));
                }
            }
            panel = panel
                .child(line(p))
                .child(
                    label(
                        match &*s.status {
                            RuntimeStatus::Ready(v) => format!("{}  ·  {v:.1} tok/s", s.endpoint),
                            RuntimeStatus::Offline => "Offline".into(),
                            RuntimeStatus::Starting(n) => {
                                format!("Starting {}", composer::readable(n))
                            }
                        },
                        p.text,
                    )
                    .wrap(),
                )
                .child(
                    row()
                        .key("open-offload-from-hw")
                        .role("button")
                        .label("Configure offload")
                        .w_full()
                        .h(26.)
                        .px(8.)
                        .radius(6.)
                        .center_y()
                        .fill(p.card)
                        .hover(p.hover)
                        .child(label("Configure 3-tier offload", p.text))
                        .on_press(|s: &mut App, tx: &mut Tx| {
                            s.command(Action::Offload, tx);
                        }),
                );
        }
        _ => {
            let filter = if o == Overlay::CommandPalette {
                panel = panel.child(
                    text_input(&s.filters.commands, BODY)
                        .key("commands")
                        .label("Commands")
                        .placeholder("Find a command", p.muted)
                        .color(p.text)
                        .w_full()
                        .h(30.)
                        .on_edit(|s: &mut App| &mut s.filters.commands),
                );
                s.filters.commands.text.to_lowercase()
            } else {
                panel = panel
                    .key("shortcuts")
                    .focusable(true)
                    .child(text("Keyboard shortcuts").font(BOLD).color(p.text));
                String::new()
            };
            for &(a, name, key) in COMMANDS {
                if !name.contains(&filter) {
                    continue;
                }
                panel = panel.child(
                    row()
                        .key(format!("{}-{name}", o.focus()))
                        .role("button")
                        .label(name)
                        .w_full()
                        .h(24.)
                        .center_y()
                        .px(6.)
                        .radius(4.)
                        .hover(p.hover)
                        .child(label(format!("/{name}"), p.text))
                        .child(spacer())
                        .child(label(key, p.secondary))
                        .on_press(move |s: &mut App, tx: &mut Tx| {
                            s.overlays.pop(tx);
                            if a != Action::Escape {
                                s.command(a, tx);
                            }
                        }),
                );
            }
        }
    }
    el().absolute(0., 0.)
        .w_full()
        .h_full()
        .child(
            el().absolute(0., 0.)
                .w_full()
                .h_full()
                .on_press(|s: &mut App, tx: &mut Tx| {
                    s.overlays.pop(tx);
                }),
        )
        .child(panel.absolute(pos.0, pos.1).hit())
}
