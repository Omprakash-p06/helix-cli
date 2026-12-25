use super::*;
pub fn view(s: &App, p: Pal, o: Overlay, w: f32, h: f32, rw: f32) -> El {
    let width = if o == Overlay::TelemetryPopover {
        300.0_f32
    } else {
        480.
    }
    .min(w - 24.);
    let mut panel = col()
        .key(o.focus().to_owned() + "-panel")
        .w(width)
        .max_h(h - 44.)
        .fill(p.surface)
        .border(1., p.focus)
        .radius(12.)
        .padding(12.)
        .gap(8.);
    let mut pos = ((w - width) / 2., 65.);
    match o {
        Overlay::ModelTray => {
            let rows = s.models().map_or(0, |m| m.rows.len().min(6));
            let extra = s.models().map_or(0, |m| {
                m.endpoints.len() + usize::from(m.busy.is_some()) + usize::from(!m.error.is_empty())
            });
            let height = 96.
                + 48. * f32::from(u16::try_from(rows.max(1)).unwrap_or(6))
                + 24. * f32::from(u16::try_from(extra).unwrap_or(1));
            let y = (h - height - 125.).max(10.);
            pos = ((w - rw - width - 20.).max(12.), y);
            panel = panel.h((h - y - 125.).max(130.)).child(
                text_input(&s.filters.models, BODY)
                    .key("filter")
                    .label("Filter models")
                    .placeholder("Search models", p.muted)
                    .color(p.text)
                    .w_full()
                    .h(30.)
                    .on_edit(|s: &mut App| &mut s.filters.models),
            );
            if let Some(m) = s.models() {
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
                    )
                }
                if let Some(job) = &m.busy {
                    panel = panel.child(label(job.to_owned(), p.secondary))
                }
                if !m.error.is_empty() {
                    panel = panel.child(label(m.error.to_owned(), p.red).wrap())
                }
                let query = s.filters.models.text.to_lowercase();
                let mut list = col()
                    .w_full()
                    .growth(rune::GrowthSpec::default())
                    .key("model-rows")
                    .virtualize(48.);
                let mut count = 0;
                for (i, r) in m.rows.iter().enumerate().filter(|(_, r)| {
                    format!("{} {}", r.name, r.quant)
                        .to_lowercase()
                        .contains(&query)
                }) {
                    count += 1;
                    let low = r.action == "Low Disk";
                    let muted = low || m.busy.is_some();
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
                                        text(composer::readable(&r.name))
                                            .font(BOLD)
                                            .color(p.text)
                                            .w_full()
                                            .truncate_fade(),
                                    )
                                    .child(label(
                                        format!(
                                            "{}   ·   {:.1} GB   ·   {}",
                                            r.quant, r.size, r.fit
                                        ),
                                        p.secondary,
                                    )),
                            )
                            .child(label(r.action, if low { p.red } else { p.text }))
                            .on_press(move |s: &mut App| {
                                if !muted {
                                    s.select_model(i)
                                }
                            }),
                    )
                }
                if count == 0 {
                    panel = panel.child(label("No matching models", p.secondary))
                }
                panel = panel.child(line(p)).child(scroll("ranked").child(list))
            }
        }
        Overlay::TelemetryPopover => {
            pos = (10., (h - 232.).max(8.));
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
                    panel = panel.child(text(t).font(MONO).color(p.secondary))
                }
            }
            panel = panel.child(line(p)).child(
                label(
                    match &*s.status {
                        RuntimeStatus::Ready(v) => format!("{}  ·  {v:.1} tok/s", s.endpoint),
                        RuntimeStatus::Offline => "Offline".into(),
                        RuntimeStatus::Starting(n) => format!("Starting {}", composer::readable(n)),
                    },
                    p.text,
                )
                .wrap(),
            )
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
                )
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
