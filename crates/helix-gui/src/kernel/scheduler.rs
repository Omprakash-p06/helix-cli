use std::collections::{HashMap, VecDeque};
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Phase {
    Ingest,
    Derive,
    React,
    Persist,
}
#[derive(Debug)]
pub struct Stage<T> {
    name: &'static str,
    phase: Phase,
    deps: Vec<&'static str>,
    pub run: fn(&mut T, &mut rune::Tx) -> bool,
}
impl<T> Stage<T> {
    pub fn new(name: &'static str, phase: Phase, run: fn(&mut T, &mut rune::Tx) -> bool) -> Self {
        Self {
            name,
            phase,
            deps: vec![],
            run,
        }
    }
    pub fn after(mut self, name: &'static str) -> Self {
        self.deps.push(name);
        self
    }
}
#[derive(Debug)]
pub struct LifecycleScheduler<T>(pub Vec<Stage<T>>);
impl<T> LifecycleScheduler<T> {
    pub fn build(mut stages: Vec<Stage<T>>) -> Result<Self, String> {
        stages.sort_by_key(|s| s.phase);
        let mut ids = HashMap::new();
        for (i, s) in stages.iter().enumerate() {
            if ids.insert(s.name, i).is_some() {
                return Err(format!("Duplicate stage {}", s.name));
            }
        }
        let mut edges = vec![Vec::new(); stages.len()];
        let mut counts = vec![0; stages.len()];
        for (i, s) in stages.iter().enumerate() {
            for dep in &s.deps {
                let j = *ids.get(dep).ok_or_else(|| format!("Unknown stage {dep}"))?;
                if stages[j].phase > s.phase {
                    return Err(format!("Later phase {dep}"));
                }
                edges[j].push(i);
                counts[i] += 1;
            }
        }
        let mut order = vec![];
        for phase in [Phase::Ingest, Phase::Derive, Phase::React, Phase::Persist] {
            let mut ready: VecDeque<_> = (0..stages.len())
                .filter(|&i| counts[i] == 0 && stages[i].phase == phase)
                .collect();
            while let Some(i) = ready.pop_front() {
                order.push(i);
                for &j in &edges[i] {
                    counts[j] -= 1;
                    if counts[j] == 0 && stages[j].phase == phase {
                        ready.push_back(j)
                    }
                }
            }
        }
        if order.len() != stages.len() {
            return Err("Lifecycle dependency cycle".into());
        }
        let mut cells: Vec<_> = stages.drain(..).map(Some).collect();
        Ok(Self(
            order.into_iter().filter_map(|i| cells[i].take()).collect(),
        ))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn graph_errors() -> Result<(), String> {
        let stage = |name| Stage::new(name, Phase::React, |_: &mut (), _| false);
        for list in [
            vec![stage("a"), stage("a")],
            vec![stage("a").after("b")],
            vec![stage("a").after("b"), stage("b").after("a")],
        ] {
            assert!(LifecycleScheduler::build(list).is_err());
        }
        let s = LifecycleScheduler::build(vec![stage("b").after("a"), stage("a")])?;
        assert_eq!(s.0[0].name, "a");
        Ok(())
    }
}
