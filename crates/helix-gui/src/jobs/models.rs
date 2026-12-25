use super::*;
impl App {
    pub fn refresh_models(&mut self) {
        if let Some(j) = &self.jobs
            && self.models().is_some_and(|m| m.busy.is_none())
        {
            if let Some(m) = self.slots.get_mut(&self.catalog) {
                m.busy = Some("Reading model catalog".into());
                m.error.clear()
            }
            let bus = j.bus.clone();
            j.rt.spawn(async move {
                let list = tokio::task::spawn_blocking(catalog)
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|r| r);
                bus.send(list.map_or_else(Event::Failure, Event::Catalog))
                    .await;
            });
        }
    }
    pub fn select_model(&mut self, i: usize) {
        let Some(m) = self.slots.get_mut(&self.catalog) else {
            return;
        };
        let Some(row) = m.rows.get(i).cloned() else {
            return;
        };
        if row.action == "Low Disk" || m.busy.is_some() || self.session.cancel.is_some() {
            return;
        }
        let Some(j) = &mut self.jobs else { return };
        if row.local_path.is_some() {
            j.server = None;
            *self.status = RuntimeStatus::Starting(row.name.clone())
        }
        m.busy = Some(format!("{} {}", row.action, row.name));
        m.error.clear();
        let bus = j.bus.clone();
        j.rt.spawn(async move {
            let result = fetch(row, bus.clone()).await;
            bus.send(result.unwrap_or_else(Event::Failure)).await;
        });
    }
}
