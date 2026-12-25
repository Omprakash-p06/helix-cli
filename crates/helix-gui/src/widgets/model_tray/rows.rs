use super::*;
impl ModelTray {
    pub(super) fn row(&self, index: usize, position: usize, cx: &Context<Self>) -> Stateful<Div> {
        let r = &self.rows[index];
        let color = match r.fit {
            "GPU" => cx.theme().success,
            "Hybrid" => cx.theme().primary,
            _ => cx.theme().warning,
        };
        let tooltip = if r.action == "Low Disk" {
            format!(
                "{} requires {:.1} GB including the 5 GB reserve",
                r.name,
                r.size + DISK_SAFETY_BUFFER_GB
            )
        } else {
            format!("{} {}", r.action, r.name)
        };
        let action = button(SharedString::from(r.name.clone()), r.action)
            .accessibility_label(format!("{} {}", r.action, r.name))
            .tooltip(tooltip)
            .disabled(r.action == "Low Disk" || self.busy)
            .on_click(cx.listener(move |s, _, w, cx| s.choose(index, w, cx)));
        div()
            .id(("model", index))
            .role(Role::ListItem)
            .aria_label(format!("{} {} {}", r.name, r.quant, r.fit))
            .flex()
            .items_center()
            .gap_2()
            .h(px(MODEL_ROW))
            .text_xs()
            .when(position == self.selected, |v| v.bg(cx.theme().secondary))
            .child(
                div()
                    .w(px(COLUMNS[0]))
                    .min_w_0()
                    .overflow_hidden()
                    .child(r.name.split('/').next_back().unwrap_or_default().to_owned())
                    .child(
                        div()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!("{} · {:.1} GB", r.quant, r.size)),
                    ),
            )
            .child(div().w(px(COLUMNS[1])).text_color(color).child(r.fit))
            .child(div().w(px(COLUMNS[2])).child(format!(
                "{}{:.0} t/s",
                if r.measured { "" } else { "~" },
                r.speed
            )))
            .child(
                div()
                    .w(px(COLUMNS[3]))
                    .child(format!("C {:.0} · M {:.0}", r.code, r.math)),
            )
            .child(div().w(px(COLUMNS[4])).child(action))
    }
    pub(super) fn choose(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(index).cloned() else {
            return;
        };
        if row.action == "Pull" {
            self.run("Pull", Some(row), cx)
        } else if row.action == "Use"
            && let Some(chat) = self.owner.upgrade()
        {
            chat.update(cx, |s, cx| {
                s.model = row.name;
                s.set_tray(None, w, cx);
                if let Some(path) = row.local_path {
                    s.start_local_model(path, cx);
                }
            })
        }
    }
}
