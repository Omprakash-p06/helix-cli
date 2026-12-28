use rune::Tracked;
use std::{any::Any, marker::PhantomData};
#[derive(Debug)]
pub struct Slot<T>(usize, PhantomData<fn() -> T>);
#[derive(Default, Debug)]
pub struct StateSlots(Vec<Box<dyn Any>>);
impl StateSlots {
    pub fn insert<T: 'static>(&mut self, v: T) -> Slot<T> {
        let i = self.0.len();
        self.0.push(Box::new(Tracked::new(v)));
        Slot(i, PhantomData)
    }
    pub fn get<T: 'static>(&self, k: &Slot<T>) -> Option<&Tracked<T>> {
        self.0.get(k.0)?.downcast_ref()
    }
    pub fn get_mut<T: 'static>(&mut self, k: &Slot<T>) -> Option<&mut Tracked<T>> {
        self.0.get_mut(k.0)?.downcast_mut()
    }
}
