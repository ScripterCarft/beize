//! A service's objects on the bus, followed – as GLib's
//! GDBusObjectManagerClient follows them, and the one way Beize does it
//! (BlueZ for the shell, iwd for the Wi-Fi service).
//!
//! The service is followed by its name (`NameOwnerChanged`) and never
//! activated: a client wakes no service for hardware that is not there.
//! When the name gets an owner, its objects are read once
//! (`GetManagedObjects`); the matches stand before that call is sent, and a
//! service's messages arrive in the order it sent them, so the reply holds
//! every change before it and the signals every one after
//! (`InterfacesAdded`, `InterfacesRemoved`, `PropertiesChanged`). When the
//! owner goes, its objects go with it, and replies meant for it count no
//! more (`generation`). Objects that could not be read are read again by
//! Beize's rule for services (`beize_varlink::retry`): the caller waits at
//! most [`Follower::timeout`] and calls [`Follower::tick`].
//!
//! Nothing here waits: the calls go out with `call_async`, the matches
//! with `add_match` (`sd_bus_add_match_async`), and the caller's loop
//! hands every event of its bus to [`Follower::handle`], which takes its
//! own and gives the others back.

use std::time::Duration;

use beize_varlink::retry::Retry;

use super::bus::{Bus, Error, Event, Value, Wait};

const BROKER: (&str, &str, &str) = (
    "org.freedesktop.DBus",
    "/org/freedesktop/DBus",
    "org.freedesktop.DBus",
);
const OBJECT_MANAGER: &str = "org.freedesktop.DBus.ObjectManager";

/// What is shown of a service's objects, kept by its signals.
pub trait Model: Default {
    /// The object at `path` with `interfaces` (`a{sa{sv}}`) came; whether
    /// the caller should look again.
    fn added(&mut self, path: &str, interfaces: &Value) -> bool;
    /// A signal of the service at `path`; whether the caller should look
    /// again.
    fn signal(&mut self, member: &str, path: &str, args: &[Value]) -> bool;
}

/// What an event the follower took did.
#[derive(Debug, PartialEq, Eq)]
pub enum Followed {
    /// The name has a new owner, or none: the model is empty again, and
    /// the caller's own calls to the old owner count no more.
    Owner(Option<String>),
    /// The new owner's objects were read.
    Loaded,
    /// The model says the caller should look again.
    Changed,
    /// Nothing the caller needs to know.
    Nothing,
}

/// An event handed to [`Follower::handle`]: taken, or not the follower's.
#[derive(Debug)]
pub enum Handled {
    Took(Followed),
    Other(Event),
}

#[derive(Debug)]
enum Pending {
    Owner,
    Objects,
}

/// A service's objects, followed on a bus the caller owns.
pub struct Follower<M> {
    service: String,
    manager: String,
    owner: Option<String>,
    /// Counts the owners: a reply asked of an earlier one is dropped.
    generation: u64,
    /// The owner asked for, and its objects read, once.
    ready: bool,
    pending: Vec<(u64, u64, Pending)>,
    /// While the owner's objects could not be read: when to read again.
    objects_again: Option<Retry>,
    model: M,
}

impl<M: Model> Follower<M> {
    /// Follows `service`, whose ObjectManager is at `manager` and whose
    /// objects lie below `namespace`: the matches, then its owner asked
    /// for.
    pub fn new(
        bus: &mut Bus,
        service: &str,
        manager: &str,
        namespace: &str,
    ) -> Result<Self, String> {
        let rules = [
            format!(
                "type='signal',sender='org.freedesktop.DBus',path='/org/freedesktop/DBus',\
                 interface='org.freedesktop.DBus',member='NameOwnerChanged',arg0='{service}'"
            ),
            format!(
                "type='signal',sender='{service}',path='{manager}',interface='{OBJECT_MANAGER}'"
            ),
            format!(
                "type='signal',sender='{service}',interface='org.freedesktop.DBus.Properties',\
                 member='PropertiesChanged',path_namespace='{namespace}'"
            ),
        ];
        for rule in &rules {
            bus.add_match(rule)
                .map_err(|e| format!("following {service}: {e}"))?;
        }
        let mut follower = Follower {
            service: service.to_owned(),
            manager: manager.to_owned(),
            owner: None,
            generation: 0,
            ready: false,
            pending: Vec::new(),
            objects_again: None,
            model: M::default(),
        };
        let cookie = bus
            .call_async(
                BROKER,
                "GetNameOwner",
                &[Value::str(service)],
                Wait::Default,
            )
            .map_err(|e| format!("following {service}: {e}"))?;
        follower.pending.push((cookie, 0, Pending::Owner));
        Ok(follower)
    }

    /// The service's unique name while it runs.
    pub fn owner(&self) -> Option<&str> {
        self.owner.as_deref()
    }

    /// Changes with each owner: what a caller asked of an earlier one
    /// counts no more.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Whether the owner is known and, if there is one, its objects read.
    pub fn ready(&self) -> bool {
        self.ready
    }

    /// How long until the objects are read again, while they could not be.
    pub fn timeout(&self) -> Option<Duration> {
        self.objects_again.as_ref().and_then(Retry::timeout)
    }

    /// Reads the objects again if they could not be read and it is time.
    pub fn tick(&mut self, bus: &mut Bus) {
        if self.objects_again.as_ref().is_some_and(Retry::due) {
            self.read_objects(bus);
        }
    }

    pub fn model(&self) -> &M {
        &self.model
    }

    pub fn model_mut(&mut self) -> &mut M {
        &mut self.model
    }

    /// Takes `event` if it is the follower's – the owner's name, the
    /// owner's signals, the replies to its own calls –: what it did; any
    /// other event comes back.
    pub fn handle(&mut self, bus: &mut Bus, event: Event) -> Handled {
        match event {
            Event::Signal(signal)
                if signal.member == "NameOwnerChanged"
                    && signal.args.first().and_then(Value::as_str) == Some(&self.service) =>
            {
                let owner = signal.args.get(2).and_then(Value::as_str);
                Handled::Took(self.owner_is(bus, owner.filter(|o| !o.is_empty())))
            }
            Event::Signal(signal) if Some(&signal.sender) == self.owner.as_ref() => {
                let look = self
                    .model
                    .signal(&signal.member, &signal.path, &signal.args);
                Handled::Took(if look {
                    Followed::Changed
                } else {
                    Followed::Nothing
                })
            }
            Event::Reply { cookie, result } => {
                let Some(i) = self.pending.iter().position(|(c, ..)| *c == cookie) else {
                    return Handled::Other(Event::Reply { cookie, result });
                };
                let (_, generation, pending) = self.pending.swap_remove(i);
                if generation != self.generation {
                    return Handled::Took(Followed::Nothing);
                }
                Handled::Took(self.replied(bus, pending, result))
            }
            other => Handled::Other(other),
        }
    }

    fn replied(
        &mut self,
        bus: &mut Bus,
        pending: Pending,
        result: Result<Vec<Value>, Error>,
    ) -> Followed {
        match (pending, result) {
            (Pending::Owner, Ok(values)) => {
                let owner = values.first().and_then(Value::as_str).map(str::to_owned);
                self.owner_is(bus, owner.as_deref())
            }
            // Not running: it comes with its name.
            (Pending::Owner, Err(_)) => {
                self.ready = true;
                Followed::Nothing
            }
            (Pending::Objects, Ok(values)) => {
                self.objects_again = None;
                self.model = M::default();
                if let Some(objects) = values.first() {
                    for (path, interfaces) in objects.entries() {
                        if let Some(path) = path.as_str() {
                            self.model.added(path, interfaces);
                        }
                    }
                }
                self.ready = true;
                Followed::Loaded
            }
            (Pending::Objects, Err(e)) => {
                self.objects_failed(&e.to_string());
                Followed::Loaded
            }
        }
    }

    /// The name has `owner` now: what the old one had goes; a new one's
    /// objects are read.
    fn owner_is(&mut self, bus: &mut Bus, owner: Option<&str>) -> Followed {
        if self.owner.as_deref() == owner {
            self.ready |= owner.is_none();
            return Followed::Nothing;
        }
        self.owner = owner.map(str::to_owned);
        self.generation += 1;
        self.pending.retain(|(.., p)| matches!(p, Pending::Owner));
        self.model = M::default();
        self.ready = self.owner.is_none();
        self.objects_again = None;
        if self.owner.is_some() {
            self.read_objects(bus);
        }
        Followed::Owner(self.owner.clone())
    }

    /// Asks the owner for its objects.
    fn read_objects(&mut self, bus: &mut Bus) {
        match bus.call_async(
            (&self.service, &self.manager, OBJECT_MANAGER),
            "GetManagedObjects",
            &[],
            Wait::Default,
        ) {
            Ok(cookie) => {
                if let Some(retry) = &mut self.objects_again {
                    retry.began();
                }
                self.pending
                    .push((cookie, self.generation, Pending::Objects));
            }
            Err(e) => self.objects_failed(&e.to_string()),
        }
    }

    /// The objects could not be read: what is shown is empty, and they are
    /// read again after the pause.
    fn objects_failed(&mut self, why: &str) {
        let retry = self.objects_again.get_or_insert_with(Retry::new);
        tracing::warn!("{}'s objects: {why}{}", self.service, retry.failed());
        self.ready = true;
    }
}
