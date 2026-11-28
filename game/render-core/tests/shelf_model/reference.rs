//! Legal words consume a presentation before the next ordinary presentation.
//! This describes events only; both sides of the law run the real renderer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Write(u8),
    Sync,
    PresentSync,
    Move,
    Spawn,
    Restore,
    Rebuild,
    Free,
    FreeTile,
    Replace,
    Remove,
    Open,
    OpenOther,
    MoveEmitter,
    OrderEmitter,
    Tint,
    Extent,
}
#[derive(Clone, Copy)]
pub struct Words {
    pub pictures: u8,
    pub producers: u8,
    pub written: u8,
    pub unread: bool,
    pub emitter: bool,
    pub tile: bool,
    pub view: bool,
}
impl Words {
    pub fn new(pictures: u8, producers: u8) -> Self {
        Self {
            pictures,
            producers,
            written: 0,
            unread: false,
            emitter: true,
            tile: producers == 3,
            view: true,
        }
    }
    pub fn events(self) -> Vec<Event> {
        let mut events = vec![Event::Sync, Event::Restore, Event::Rebuild];
        events.extend(
            (0..self.pictures)
                .filter(|i| self.written & (1 << i) == 0)
                .map(Event::Write),
        );
        if !self.unread {
            events.extend([
                Event::PresentSync,
                Event::Move,
                Event::Spawn,
                Event::Replace,
            ]);
            if self.tile && self.view {
                events.push(Event::FreeTile);
            }
            if self.emitter {
                events.extend([
                    Event::Free,
                    Event::MoveEmitter,
                    Event::OrderEmitter,
                    Event::Tint,
                    Event::Extent,
                ]);
            }
        }
        if self.view {
            events.push(Event::Remove);
        }
        events
    }
    pub fn apply(&mut self, event: Event) {
        match event {
            Event::Write(i) => self.written |= 1 << i,
            Event::Sync | Event::PresentSync => self.unread = false,
            Event::Rebuild => {}
            Event::Remove => self.view = false,
            Event::Open => self.view = true,
            Event::OpenOther => {}
            Event::Restore => {
                self.emitter = true;
                self.tile = self.producers == 3;
                self.unread = true;
            }
            Event::Free => {
                self.emitter = false;
                self.unread = true;
            }
            Event::Replace => {
                self.emitter = true;
                self.unread = true;
            }
            Event::FreeTile => {
                self.tile = false;
                self.unread = true;
            }
            Event::Move
            | Event::Spawn
            | Event::MoveEmitter
            | Event::OrderEmitter
            | Event::Tint
            | Event::Extent => self.unread = true,
        }
    }
}
