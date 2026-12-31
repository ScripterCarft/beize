//! Sound in the control center (ADR 0035 §5): the default output's volume
//! and mute, which output plays and which input records – over libpulse to
//! `pipewire-pulse`, the way GNOME Shell (libgvc) and KDE (plasma-pa) go.
//! Nothing of the sound passes the shell, only commands.
//!
//! libpulse runs on the shell's loop (`mainloop`), with no thread and no
//! timer of the shell's. At the start the shell reads the server, every
//! sink and every source once; then it hears what changed (a subscription
//! to sinks, sources and the server) and asks for that alone – the one sink
//! or source by its index, as libgvc does –, and one removed goes by its
//! index. An output is a sink, or each port of a sink that has several
//! (speakers and headphones of one card), as GNOME lists them; a port with
//! nothing plugged in is none. An input is a source the same way; a sink's
//! monitor is none (GNOME, macOS list only microphones and line-ins).
//!
//! Headphones that connect over Bluetooth play at once, as on macOS: a
//! Bluetooth output that comes while the shell runs becomes the default.
//! When they go, WirePlumber falls back to the output chosen before. Their
//! microphone does not become the input by itself: recording through it
//! switches them to the headset profile, which plays worse (ADR 0035 §2).
//!
//! The volume while a finger drags it: each new value goes out at once, but
//! one at a time – while one is on its way, only the newest waits, and goes
//! when the server answered (an event, not a timer).
//!
//! If the server goes (pipewire-pulse stopped) or cannot be reached, the
//! shell connects anew by the one rule for services (beize_varlink::retry):
//! at once after a connection that answered and ran a while, otherwise
//! after a pause that grows to a minute – so it comes back once the socket
//! does, and a broken server costs a try a minute.
//!
//! Whether a change of the volume was the user's comes from PipeWire
//! itself (`routes`): the volume display shows only those.

mod ffi;
mod mainloop;
mod pods;
mod routes;
mod wishes;

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::fmt;
use std::os::fd::RawFd;
use std::ptr;
use std::time::Duration;

use beize_varlink::retry::Retry;
use tracing::{info, warn};

pub use mainloop::Wait;
pub use wishes::{Open, Whose, Wish};

/// A step of the volume keys: 1/16, as macOS' sixteen.
const STEPS: f32 = 16.0;

/// One place sound can go, or come from (an input).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    /// As the control center says it: the port and its sink, or the sink.
    pub label: String,
    sink: String,
    port: Option<String>,
}

impl Output {
    /// Its symbol (Phosphor): Bluetooth headphones, a screen's sound over
    /// HDMI or DisplayPort, a microphone, else a speaker.
    pub fn symbol(&self, input: bool) -> &'static str {
        if self.sink.starts_with("bluez_") {
            "headphones"
        } else if input {
            "microphone"
        } else if self.sink.contains("hdmi") || self.label.contains("HDMI") {
            "monitor"
        } else {
            "speaker-high"
        }
    }
}

/// The sound now, as the control center shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Now {
    /// The default output's volume, 0 to 1 (an amplified one counts as 1).
    pub volume: f32,
    pub muted: bool,
    pub outputs: Vec<Output>,
    /// Which of `outputs` plays.
    pub chosen: Option<usize>,
    /// The inputs, and which records.
    pub inputs: Vec<Output>,
    pub input: Option<usize>,
}

impl Now {
    /// The Bluetooth devices that play or record, by their addresses as
    /// BlueZ' paths have them (`30_0E_43_3A_DD_2B`).
    pub fn bluetooth(&self) -> Vec<String> {
        self.outputs
            .iter()
            .chain(&self.inputs)
            .filter_map(|o| bluetooth_address(&o.sink))
            .collect()
    }
}

/// The address in a Bluetooth sink's or source's name, `bluez_output.<address>.<n>`.
fn bluetooth_address(name: &str) -> Option<String> {
    let (kind, rest) = name.split_once('.')?;
    let address = rest.split('.').next()?;
    ["bluez_output", "bluez_input"]
        .contains(&kind)
        .then(|| address.replace(':', "_"))
}

impl fmt::Display for Now {
    /// For the journal and the tests: `75 % on <output>`, `muted` before
    /// `on` when so.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} %", (self.volume * 100.0).round())?;
        if self.muted {
            f.write_str(" muted")?;
        }
        match self.chosen.and_then(|i| self.outputs.get(i)) {
            Some(output) => write!(f, " on {}", output.label),
            None => f.write_str(" on nothing"),
        }
    }
}

/// Whether `is` plays on the output `was` played on: then its level glides
/// from the one before; another output's – headphones that came, another
/// chosen – is its own, set where it is.
pub fn same_output(was: Option<&Now>, is: Option<&Now>) -> bool {
    fn output(now: Option<&Now>) -> Option<&Output> {
        now.and_then(|n| n.chosen.and_then(|i| n.outputs.get(i)))
    }
    output(was).is_some() && output(was) == output(is)
}

/// A sink as the server said it.
#[derive(Clone, Debug, PartialEq)]
struct Sink {
    index: u32,
    name: String,
    description: String,
    volume: ffi::Cvolume,
    muted: bool,
    /// Its ports with something plugged in, by name and description.
    ports: Vec<(String, String)>,
    active_port: Option<String>,
    /// It has ports, and nothing is plugged into any.
    unplugged: bool,
    /// Its card (a Bluetooth device's: one for all its profiles).
    card: u32,
    /// The device's route it plays on (`routes`): none for a sink of no
    /// device's.
    place: Option<routes::Place>,
}

/// What libpulse's callbacks change; they get its address.
struct Shared {
    context: *mut ffi::Context,
    ready: bool,
    failed: bool,
    default_sink: Option<String>,
    sinks: Vec<Sink>,
    default_source: Option<String>,
    /// The sources that are inputs (no monitors).
    sources: Vec<Sink>,
    /// The lists being read whole – at the start, the sinks, then the
    /// sources –, and whether to read them once more after (one changed
    /// meanwhile).
    gathering: Option<Vec<Sink>>,
    gathering_sources: Option<Vec<Sink>>,
    /// The cards of Bluetooth devices connected ([`follows`]).
    bluetooth_cards: Vec<u32>,
    again: bool,
    changed: bool,
    /// A volume on its way, and the newest waiting behind it.
    sending: bool,
    waiting: Option<(CString, ffi::Cvolume)>,
}

/// The connection to the sound server.
pub struct Sound {
    shared: Box<Shared>,
    /// When to connect again while there is no connection.
    retry: Retry,
    /// After the context: it uses the loop until it is gone.
    mainloop: mainloop::Mainloop,
    /// Whether a change was the user's.
    routes: routes::Routes,
    /// How many of the turn's watches are libpulse's; the routes' after.
    pulse_watches: usize,
}

impl Sound {
    /// Connects; the sound comes with the server's answers, in later turns.
    pub fn new() -> Sound {
        let mut sound = Sound {
            shared: Box::new(Shared {
                context: ptr::null_mut(),
                ready: false,
                failed: false,
                default_sink: None,
                sinks: Vec::new(),
                default_source: None,
                sources: Vec::new(),
                gathering: None,
                gathering_sources: None,
                bluetooth_cards: Vec::new(),
                again: false,
                changed: false,
                sending: false,
                waiting: None,
            }),
            mainloop: mainloop::Mainloop::new(),
            retry: Retry::new(),
            routes: routes::Routes::new(),
            pulse_watches: 0,
        };
        sound.connect();
        sound
    }

    fn connect(&mut self) {
        let shared: *mut Shared = &raw mut *self.shared;
        // SAFETY: the loop's API lives as long as `self`, the context goes
        // before it (`drop`, `dispatch`); the callbacks get `shared`, a box
        // that outlives the context.
        unsafe {
            let context = ffi::pa_context_new(self.mainloop.api(), c"Beize Shell".as_ptr());
            if context.is_null() {
                warn!("sound: pa_context_new failed{}", self.retry.failed());
                return;
            }
            self.retry.began();
            self.shared.context = context;
            self.shared.ready = false;
            self.shared.failed = false;
            ffi::pa_context_set_state_callback(context, Some(state_changed), shared.cast());
            ffi::pa_context_set_subscribe_callback(context, Some(subscribed), shared.cast());
            if ffi::pa_context_connect(context, ptr::null(), ffi::CONTEXT_NOFLAGS, ptr::null()) < 0
            {
                warn!("sound: connecting: {}", error(context));
                self.shared.failed = true;
            }
        }
    }

    /// The descriptors to wait on this turn.
    pub fn watches(&mut self) -> Vec<(RawFd, Wait)> {
        let mut watches = self.mainloop.watches();
        self.pulse_watches = watches.len();
        watches.extend(self.routes.fd().map(|fd| (fd, Wait::Read)));
        watches
    }

    /// How long the turn may wait for libpulse, or until connecting again;
    /// none for a connection that failed already as it was made, so
    /// `dispatch` handles it at once.
    pub fn timeout(&self) -> Option<Duration> {
        let pulse = self.pulse_timeout();
        match (pulse, self.routes.timeout()) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    fn pulse_timeout(&self) -> Option<Duration> {
        if self.shared.context.is_null() {
            return self.retry.timeout();
        }
        if self.shared.failed {
            return Some(Duration::ZERO);
        }
        self.mainloop.timeout()
    }

    /// After the turn's wait, with which of `watches` are ready: libpulse
    /// handles what came; a connection that ended is made anew by
    /// [`Retry`].
    pub fn dispatch(&mut self, ready: &[usize]) {
        let pulse: Vec<usize> = ready
            .iter()
            .copied()
            .filter(|&i| i < self.pulse_watches)
            .collect();
        self.routes
            .dispatch(ready.iter().any(|&i| i >= self.pulse_watches));
        self.mainloop.dispatch(&pulse);
        if self.shared.ready {
            self.retry.answered();
        }
        if self.shared.failed && !self.shared.context.is_null() {
            let worked = self.shared.ready;
            self.disconnect();
            self.shared.changed = true;
            match self.retry.ended(worked) {
                Ok(()) => warn!("sound: the server went; asked again"),
                Err(pause) => warn!("sound: the connection ended{pause}"),
            }
        }
        if self.shared.context.is_null() && self.retry.due() {
            self.connect();
        }
    }

    /// Whether the server fails: from a failure until it is ready again
    /// (`Retry::failing`).
    pub fn failing(&self) -> bool {
        self.retry.failing()
    }

    /// The control center opens: without a server, asked at once.
    pub fn again(&mut self) {
        self.retry.ask_now();
    }

    fn disconnect(&mut self) {
        let context = std::mem::replace(&mut self.shared.context, ptr::null_mut());
        if context.is_null() {
            return;
        }
        // SAFETY: the context this made; its callbacks are cleared before it
        // goes, so none reaches `shared` afterwards.
        unsafe {
            ffi::pa_context_set_state_callback(context, None, ptr::null_mut());
            ffi::pa_context_set_subscribe_callback(context, None, ptr::null_mut());
            ffi::pa_context_disconnect(context);
            ffi::pa_context_unref(context);
        }
        let shared = &mut *self.shared;
        shared.ready = false;
        shared.sinks.clear();
        shared.default_sink = None;
        shared.sources.clear();
        shared.default_source = None;
        shared.gathering = None;
        shared.gathering_sources = None;
        shared.bluetooth_cards.clear();
        shared.sending = false;
        shared.waiting = None;
    }

    /// Whether the user changed the chosen output's volume or mute since
    /// asked (`routes`) – a key, an app, the headphones' own buttons; not
    /// WirePlumber restoring it, not a first level.
    pub fn take_wanted(&mut self) -> bool {
        let wanted = self.routes.take_wanted();
        if wanted.is_empty() {
            return false;
        }
        // The two servers tell of an output on their own: which one plays may
        // be known only after its level changed.
        let Some(place) = self.default().and_then(|sink| sink.place) else {
            self.routes.keep_wanted(wanted);
            return false;
        };
        let plays = wanted.contains(&place);
        if !plays {
            info!("sound routes: changed by the user, but not the output that plays");
        }
        plays
    }

    /// The streams of apps that want to record or film, if that changed since asked.
    pub fn take_wishes(&mut self) -> Option<Open> {
        self.routes.take_wishes()
    }

    pub fn wishes(&self) -> &wishes::Wishes {
        self.routes.wishes()
    }

    /// Lets the stream have its `wish`, or ends it.
    pub fn answer_wish(&mut self, stream: u32, wish: &Wish, allow: bool) {
        self.routes.answer(stream, wish, allow);
    }

    /// The sound now, once it changed since the last asked: `Some(None)`
    /// when there is none (no server, no output).
    pub fn take_changed(&mut self) -> Option<Option<Now>> {
        if !std::mem::take(&mut self.shared.changed) {
            return None;
        }
        Some(self.now())
    }

    /// The sound now: the one place it is; none without a server or an
    /// output. A volume the shell set is in it at once.
    pub fn now(&self) -> Option<Now> {
        let default = self.default()?;
        let (outputs, chosen) = listed(&self.shared.sinks, Some(&default.name));
        let (inputs, input) = listed(&self.shared.sources, self.shared.default_source.as_deref());
        // SAFETY: a valid volume.
        let max = unsafe { ffi::pa_cvolume_max(&default.volume) };
        Some(Now {
            volume: (max as f32 / ffi::VOLUME_NORM as f32).min(1.0),
            muted: default.muted,
            outputs,
            chosen,
            inputs,
            input,
        })
    }

    /// The default output's sink.
    fn default(&self) -> Option<&Sink> {
        let name = self.shared.default_sink.as_ref()?;
        self.shared.sinks.iter().find(|s| &s.name == name)
    }

    /// Sets the default output's volume, 0 to 1, keeping its balance.
    pub fn set_volume(&mut self, volume: f32) {
        let Some(sink) = self.default() else {
            return;
        };
        let Ok(name) = CString::new(sink.name.clone()) else {
            return;
        };
        let mut cv = sink.volume;
        let target = (volume.clamp(0.0, 1.0) * ffi::VOLUME_NORM as f32).round() as u32;
        // SAFETY: a valid volume; scaled in place.
        unsafe { ffi::pa_cvolume_scale(&mut cv, target) };
        // Shown at once, before the server's answer, which then brings
        // nothing new.
        if let Some(sink) = self.default_mut()
            && sink.volume != cv
        {
            sink.volume = cv;
            self.shared.changed = true;
        }
        if self.shared.sending {
            self.shared.waiting = Some((name, cv));
        } else {
            send_volume(&raw mut *self.shared, &name, &cv);
        }
    }

    fn default_mut(&mut self) -> Option<&mut Sink> {
        let name = self.shared.default_sink.clone()?;
        self.shared.sinks.iter_mut().find(|s| s.name == name)
    }

    /// Mutes the default output, or no more.
    pub fn set_muted(&mut self, muted: bool) {
        let Some(sink) = self.default() else {
            return;
        };
        let Ok(name) = CString::new(sink.name.clone()) else {
            return;
        };
        // SAFETY: a ready context; the operation is dropped at once.
        unsafe {
            unref(ffi::pa_context_set_sink_mute_by_name(
                self.shared.context,
                name.as_ptr(),
                c_int::from(muted),
                None,
                ptr::null_mut(),
            ));
        }
    }

    /// A volume key, as on macOS: up and down by a sixteenth (up unmutes),
    /// mute toggles.
    pub fn key(&mut self, key: beize_ui::VolumeKey) -> bool {
        let Some(now) = self.now() else {
            return false;
        };
        let step = |by: f32| ((now.volume * STEPS).round() + by) / STEPS;
        match key {
            beize_ui::VolumeKey::Up => {
                if now.muted {
                    self.set_muted(false);
                }
                self.set_volume(step(1.0));
            }
            beize_ui::VolumeKey::Down => self.set_volume(step(-1.0)),
            beize_ui::VolumeKey::Mute => self.set_muted(!now.muted),
        }
        true
    }

    /// Plays on `output`: its port on its sink, and that sink the default
    /// (WirePlumber moves what plays there).
    pub fn choose(&mut self, output: &Output) {
        let Ok(sink) = CString::new(output.sink.clone()) else {
            return;
        };
        let context = self.shared.context;
        if context.is_null() {
            return;
        }
        // SAFETY: a context; the operations are dropped at once.
        unsafe {
            if let Some(port) = output
                .port
                .as_ref()
                .and_then(|p| CString::new(p.clone()).ok())
            {
                unref(ffi::pa_context_set_sink_port_by_name(
                    context,
                    sink.as_ptr(),
                    port.as_ptr(),
                    None,
                    ptr::null_mut(),
                ));
            }
            unref(ffi::pa_context_set_default_sink(
                context,
                sink.as_ptr(),
                None,
                ptr::null_mut(),
            ));
        }
    }
}

impl Sound {
    /// Records from `input`: its port on its source, and that source the
    /// default (WirePlumber moves what records there).
    pub fn choose_input(&mut self, input: &Output) {
        let Ok(source) = CString::new(input.sink.clone()) else {
            return;
        };
        let context = self.shared.context;
        if context.is_null() {
            return;
        }
        // SAFETY: a context; the operations are dropped at once.
        unsafe {
            if let Some(port) = input
                .port
                .as_ref()
                .and_then(|p| CString::new(p.clone()).ok())
            {
                unref(ffi::pa_context_set_source_port_by_name(
                    context,
                    source.as_ptr(),
                    port.as_ptr(),
                    None,
                    ptr::null_mut(),
                ));
            }
            unref(ffi::pa_context_set_default_source(
                context,
                source.as_ptr(),
                None,
                ptr::null_mut(),
            ));
        }
    }
}

/// Whether a sink that came while the shell runs becomes the default: the
/// first of a Bluetooth device that connected (pipewire-pulse names them
/// `bluez_output.<address>.<n>`), as macOS plays on headphones as they
/// connect. A device's card stays while its profile changes (A2DP to the
/// headset's and back, a new sink each time): its later sinks do not take
/// the sound from an output chosen since. `cards` are those of Bluetooth
/// heard; a card removed leaves them (`subscribed`).
fn follows(name: &str, card: u32, cards: &mut Vec<u32>) -> bool {
    if !name.starts_with("bluez_output.") || cards.contains(&card) {
        return false;
    }
    cards.push(card);
    true
}

impl Drop for Sound {
    fn drop(&mut self) {
        // The context before the loop it runs on.
        self.disconnect();
    }
}

/// The context's last error.
///
/// # Safety
/// `context` is a live context.
unsafe fn error(context: *mut ffi::Context) -> String {
    // SAFETY: the caller's; pa_strerror returns a static string.
    unsafe {
        CStr::from_ptr(ffi::pa_strerror(ffi::pa_context_errno(context)))
            .to_string_lossy()
            .into_owned()
    }
}

/// Drops an operation libpulse returned (null if it failed at once).
///
/// # Safety
/// `o` is null or an operation libpulse returned.
unsafe fn unref(o: *mut ffi::Operation) {
    if !o.is_null() {
        // SAFETY: the caller's.
        unsafe { ffi::pa_operation_unref(o) };
    }
}

fn text(p: *const c_char) -> Option<String> {
    // SAFETY: libpulse's strings are null or NUL-terminated, alive in the
    // callback that has them.
    (!p.is_null()).then(|| unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned())
}

/// Sends a volume; its answer sends the one waiting, if any.
fn send_volume(shared: *mut Shared, name: &CStr, cv: &ffi::Cvolume) {
    // SAFETY: `shared` is the live box the callbacks get; the context is
    // ready or null (nothing sent).
    unsafe {
        let context = (*shared).context;
        if context.is_null() {
            return;
        }
        let o = ffi::pa_context_set_sink_volume_by_name(
            context,
            name.as_ptr(),
            cv,
            Some(volume_sent),
            shared.cast(),
        );
        (*shared).sending = !o.is_null();
        unref(o);
    }
}

unsafe extern "C" fn volume_sent(_: *mut ffi::Context, _: c_int, shared: *mut c_void) {
    let shared = shared.cast::<Shared>();
    // SAFETY: the box `send_volume` gave, alive while its context is.
    unsafe {
        (*shared).sending = false;
        if let Some((name, cv)) = (*shared).waiting.take() {
            send_volume(shared, &name, &cv);
        }
    }
}

unsafe extern "C" fn state_changed(context: *mut ffi::Context, shared: *mut c_void) {
    let shared = shared.cast::<Shared>();
    // SAFETY: libpulse calls this with the context and the box it was
    // given; the box outlives the context.
    unsafe {
        match ffi::pa_context_get_state(context) {
            ffi::CONTEXT_READY => {
                (*shared).ready = true;
                unref(ffi::pa_context_subscribe(
                    context,
                    ffi::SUBSCRIPTION_MASK,
                    None,
                    ptr::null_mut(),
                ));
                gather(shared);
            }
            ffi::CONTEXT_FAILED | ffi::CONTEXT_TERMINATED => {
                warn!("sound: {}", error(context));
                (*shared).failed = true;
            }
            _ => {}
        }
    }
}

/// What changed: a sink removed goes; a sink new or changed is asked for
/// alone, the server's default likewise. While the whole list is being
/// read, it is read once more after.
unsafe extern "C" fn subscribed(
    context: *mut ffi::Context,
    event: c_int,
    index: u32,
    shared: *mut c_void,
) {
    let shared = shared.cast::<Shared>();
    // SAFETY: as `state_changed`.
    unsafe {
        // A card that went, even while the lists are read: a device that
        // comes back plays again ([`follows`]).
        if event & ffi::FACILITY_MASK == ffi::FACILITY_CARD {
            if event & ffi::TYPE_MASK == ffi::TYPE_REMOVE {
                (*shared).bluetooth_cards.retain(|&c| c != index);
            }
            return;
        }
        if (*shared).gathering.is_some() || (*shared).gathering_sources.is_some() {
            (*shared).again = true;
            return;
        }
        match (event & ffi::FACILITY_MASK, event & ffi::TYPE_MASK) {
            (ffi::FACILITY_SINK, ffi::TYPE_REMOVE) => {
                let before = (*shared).sinks.len();
                (*shared).sinks.retain(|s| s.index != index);
                (*shared).changed |= (*shared).sinks.len() != before;
            }
            (ffi::FACILITY_SINK, _) => unref(ffi::pa_context_get_sink_info_by_index(
                context,
                index,
                Some(sink_changed),
                shared.cast(),
            )),
            (ffi::FACILITY_SOURCE, ffi::TYPE_REMOVE) => {
                let before = (*shared).sources.len();
                (*shared).sources.retain(|s| s.index != index);
                (*shared).changed |= (*shared).sources.len() != before;
            }
            (ffi::FACILITY_SOURCE, _) => unref(ffi::pa_context_get_source_info_by_index(
                context,
                index,
                Some(source_changed),
                shared.cast(),
            )),
            (ffi::FACILITY_SERVER, _) => unref(ffi::pa_context_get_server_info(
                context,
                Some(server_changed),
                shared.cast(),
            )),
            _ => {}
        }
    }
}

/// The server's default sink, after a change.
unsafe extern "C" fn server_changed(
    _: *mut ffi::Context,
    info: *const ffi::ServerInfo,
    shared: *mut c_void,
) {
    let shared = shared.cast::<Shared>();
    // SAFETY: as `server_info`.
    unsafe {
        if info.is_null() {
            return;
        }
        let default = text((*info).default_sink_name);
        if (*shared).default_sink != default {
            (*shared).default_sink = default;
            (*shared).changed = true;
        }
        let default = text((*info).default_source_name);
        if (*shared).default_source != default {
            (*shared).default_source = default;
            (*shared).changed = true;
        }
    }
}

/// One sink, after it changed or came: in its place, or added. Unchanged –
/// the answer to the shell's own volume, already shown – it is nothing new.
/// Bluetooth headphones that came play at once ([`follows`]).
unsafe extern "C" fn sink_changed(
    context: *mut ffi::Context,
    info: *const ffi::SinkInfo,
    eol: c_int,
    shared: *mut c_void,
) {
    let shared = shared.cast::<Shared>();
    // SAFETY: as `server_info`.
    unsafe {
        if eol != 0 || info.is_null() {
            return;
        }
        let Some(mut sink) = sink_of(&*info) else {
            return;
        };
        // While the shell's own volume is on its way, what the server says
        // of it is older: the slider follows the finger.
        let own = ((*shared).sending || (*shared).waiting.is_some())
            && (*shared).default_sink.as_ref() == Some(&sink.name);
        let sinks = &mut (*shared).sinks;
        if own && let Some(known) = sinks.iter().find(|s| s.index == sink.index) {
            sink.volume = known.volume;
        }
        match sinks.iter_mut().find(|s| s.index == sink.index) {
            Some(known) if *known == sink => {}
            Some(known) => {
                *known = sink;
                (*shared).changed = true;
            }
            None => {
                if follows(&sink.name, sink.card, &mut (*shared).bluetooth_cards)
                    && !context.is_null()
                    && let Ok(name) = CString::new(sink.name.clone())
                {
                    info!("sound: {} connected, it plays", sink.description);
                    unref(ffi::pa_context_set_default_sink(
                        context,
                        name.as_ptr(),
                        None,
                        ptr::null_mut(),
                    ));
                }
                sinks.push(sink);
                (*shared).changed = true;
            }
        }
    }
}

/// One source, after it changed or came: in its place, or added; a sink's
/// monitor is no input.
unsafe extern "C" fn source_changed(
    _: *mut ffi::Context,
    info: *const ffi::SinkInfo,
    eol: c_int,
    shared: *mut c_void,
) {
    let shared = shared.cast::<Shared>();
    // SAFETY: as `server_info`; libpulse's source info has the sink info's
    // layout (`ffi::SinkInfo`).
    unsafe {
        if eol != 0 || info.is_null() || (*info).monitor != ffi::INVALID_INDEX {
            return;
        }
        let Some(source) = sink_of(&*info) else {
            return;
        };
        let sources = &mut (*shared).sources;
        match sources.iter_mut().find(|s| s.index == source.index) {
            Some(known) if *known == source => {}
            Some(known) => {
                *known = source;
                (*shared).changed = true;
            }
            None => {
                sources.push(source);
                (*shared).changed = true;
            }
        }
    }
}

/// The outputs (or inputs) to choose from, and which plays: a sink, or
/// each of its ports if it has several; nothing plugged in, none (ADR 0035
/// §5).
fn listed(sinks: &[Sink], default: Option<&str>) -> (Vec<Output>, Option<usize>) {
    let mut outputs = Vec::new();
    let mut chosen = None;
    for sink in sinks.iter().filter(|s| !s.unplugged) {
        let default = Some(sink.name.as_str()) == default;
        if sink.ports.len() <= 1 {
            if default {
                chosen = Some(outputs.len());
            }
            outputs.push(Output {
                label: plain(&sink.description).to_owned(),
                sink: sink.name.clone(),
                port: None,
            });
            continue;
        }
        for (port, description) in &sink.ports {
            if default && sink.active_port.as_ref() == Some(port) {
                chosen = Some(outputs.len());
            }
            outputs.push(Output {
                label: format!("{description} – {}", plain(&sink.description)),
                sink: sink.name.clone(),
                port: Some(port.clone()),
            });
        }
    }
    (outputs, chosen)
}

/// A device's name without what ALSA's profile adds to every one of them
/// ("EDIFIER M60 Analog Stereo"): the device, as macOS names it.
fn plain(description: &str) -> &str {
    [" Analog Stereo", " Analog Mono", " Mono"]
        .iter()
        .find_map(|suffix| description.strip_suffix(suffix))
        .filter(|rest| !rest.is_empty())
        .unwrap_or(description)
}

/// Asks for the defaults, then all sinks and sources; once more after the
/// answer if something changed meanwhile.
///
/// # Safety
/// `shared` is the live box of a ready context.
unsafe fn gather(shared: *mut Shared) {
    // SAFETY: the caller's.
    unsafe {
        if (*shared).gathering.is_some() || (*shared).gathering_sources.is_some() {
            (*shared).again = true;
            return;
        }
        (*shared).gathering = Some(Vec::new());
        (*shared).again = false;
        unref(ffi::pa_context_get_server_info(
            (*shared).context,
            Some(server_info),
            shared.cast(),
        ));
    }
}

unsafe extern "C" fn server_info(
    context: *mut ffi::Context,
    info: *const ffi::ServerInfo,
    shared: *mut c_void,
) {
    let shared = shared.cast::<Shared>();
    // SAFETY: as `state_changed`; `info` is valid in the callback, or null.
    unsafe {
        if !info.is_null() {
            (*shared).default_sink = text((*info).default_sink_name);
            (*shared).default_source = text((*info).default_source_name);
        }
        unref(ffi::pa_context_get_sink_info_list(
            context,
            Some(sink_info),
            shared.cast(),
        ));
    }
}

unsafe extern "C" fn sink_info(
    context: *mut ffi::Context,
    info: *const ffi::SinkInfo,
    eol: c_int,
    shared: *mut c_void,
) {
    let shared = shared.cast::<Shared>();
    // SAFETY: as `server_info`; the ports array holds `n_ports` entries.
    unsafe {
        if eol != 0 {
            let gathered = (*shared).gathering.take().unwrap_or_default();
            (*shared).sinks = gathered;
            // Then the sources.
            (*shared).gathering_sources = Some(Vec::new());
            unref(ffi::pa_context_get_source_info_list(
                context,
                Some(source_info),
                shared.cast(),
            ));
            return;
        }
        if info.is_null() {
            return;
        }
        if let (Some(sink), Some(gathering)) = (sink_of(&*info), &mut (*shared).gathering) {
            // Connected before: theirs is the sound as it is.
            follows(&sink.name, sink.card, &mut (*shared).bluetooth_cards);
            gathering.push(sink);
        }
    }
}

/// Each source while the list is read; a sink's monitor is no input. At
/// its end the lists are read.
unsafe extern "C" fn source_info(
    _: *mut ffi::Context,
    info: *const ffi::SinkInfo,
    eol: c_int,
    shared: *mut c_void,
) {
    let shared = shared.cast::<Shared>();
    // SAFETY: as `sink_info`; the source info has the sink info's layout.
    unsafe {
        if eol != 0 {
            let gathered = (*shared).gathering_sources.take().unwrap_or_default();
            (*shared).sources = gathered;
            (*shared).changed = true;
            if (*shared).again {
                gather(shared);
            }
            return;
        }
        if info.is_null() || (*info).monitor != ffi::INVALID_INDEX {
            return;
        }
        if let (Some(source), Some(gathering)) = (sink_of(&*info), &mut (*shared).gathering_sources)
        {
            gathering.push(source);
        }
    }
}

/// A sink as libpulse describes it: its ports with something plugged in.
///
/// # Safety
/// `info` is libpulse's, valid in the callback that has it; its ports
/// array holds `n_ports` entries.
unsafe fn sink_of(info: &ffi::SinkInfo) -> Option<Sink> {
    let name = text(info.name)?;
    let mut ports = Vec::new();
    if !info.ports.is_null() {
        for i in 0..info.n_ports as usize {
            // SAFETY: the caller's.
            let port = unsafe { *info.ports.add(i) };
            if port.is_null() {
                continue;
            }
            // SAFETY: a port of the sink, valid with it.
            let port = unsafe { &*port };
            if port.available == ffi::PORT_AVAILABLE_NO {
                continue;
            }
            if let (Some(name), Some(description)) = (text(port.name), text(port.description)) {
                ports.push((name, beize_ui::text::printable(&description)));
            }
        }
    }
    let unplugged = info.n_ports > 0 && ports.is_empty();
    let active_port = (!info.active_port.is_null())
        // SAFETY: the sink's active port, valid with it.
        .then(|| text(unsafe { (*info.active_port).name }))
        .flatten();
    Some(Sink {
        index: info.index,
        // What the device calls itself, shown as it is (`printable`).
        description: beize_ui::text::printable(
            &text(info.description).unwrap_or_else(|| name.clone()),
        ),
        name,
        volume: info.volume,
        muted: info.mute != 0,
        ports,
        active_port,
        unplugged,
        card: info.card,
        // SAFETY: the sink's properties, valid with it.
        place: unsafe { place(info.proplist) },
    })
}

/// The device's route a sink plays on, by its properties: pipewire-pulse
/// gives each sink its node's, `device.id` and `card.profile.device`.
///
/// # Safety
/// `proplist` is null or libpulse's, valid for the call.
unsafe fn place(proplist: *mut c_void) -> Option<routes::Place> {
    if proplist.is_null() {
        return None;
    }
    let number = |key: &CStr| {
        // SAFETY: the caller's; the text is the list's, read at once.
        text(unsafe { ffi::pa_proplist_gets(proplist, key.as_ptr()) })?
            .parse()
            .ok()
    };
    Some((number(c"device.id")?, number(c"card.profile.device")?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(label: &str) -> Output {
        Output {
            label: label.into(),
            sink: "s".into(),
            port: None,
        }
    }

    /// The level glides on the output that played before; another one's –
    /// new headphones, one chosen – and the first are set where they are.
    #[test]
    fn a_level_glides_only_on_the_same_output() {
        let now = |chosen: Option<usize>, volume: f32| Now {
            volume,
            muted: false,
            outputs: vec![output("Speakers"), output("AirPods")],
            chosen,
            inputs: Vec::new(),
            input: None,
        };
        let speakers = now(Some(0), 0.4);
        assert!(same_output(Some(&speakers), Some(&now(Some(0), 0.6))));
        assert!(!same_output(Some(&speakers), Some(&now(Some(1), 0.6))));
        assert!(!same_output(None, Some(&speakers)));
        assert!(!same_output(Some(&now(None, 0.4)), Some(&now(None, 0.6))));
        assert!(!same_output(Some(&speakers), None));
    }

    #[test]
    fn says_the_sound() {
        let now = Now {
            volume: 0.75,
            muted: false,
            outputs: vec![output("Speakers"), output("HDMI")],
            chosen: Some(1),
            inputs: Vec::new(),
            input: None,
        };
        assert_eq!(now.to_string(), "75 % on HDMI");
        let muted = Now {
            muted: true,
            chosen: None,
            ..now
        };
        assert_eq!(muted.to_string(), "75 % muted on nothing");
    }

    /// A sink of `name` as libpulse says it, with a port for each of
    /// `plugged`.
    fn said(name: &CStr, plugged: &[bool], volume: u32) -> Sink {
        with_info(name, plugged, volume, |info| {
            // SAFETY: a sink as libpulse gives it.
            unsafe { sink_of(info) }.unwrap()
        })
    }

    fn with_info<T>(
        name: &CStr,
        plugged: &[bool],
        volume: u32,
        with: impl FnOnce(&ffi::SinkInfo) -> T,
    ) -> T {
        let mut ports: Vec<ffi::SinkPortInfo> = plugged
            .iter()
            .map(|&is| {
                // SAFETY: plain numbers and pointers; zero is a value of each.
                let mut port: ffi::SinkPortInfo = unsafe { std::mem::zeroed() };
                port.name = c"port".as_ptr();
                port.description = c"Port".as_ptr();
                if !is {
                    port.available = ffi::PORT_AVAILABLE_NO;
                }
                port
            })
            .collect();
        let mut pointers: Vec<*mut ffi::SinkPortInfo> =
            ports.iter_mut().map(ptr::from_mut).collect();
        // SAFETY: as above.
        let mut info: ffi::SinkInfo = unsafe { std::mem::zeroed() };
        info.name = name.as_ptr();
        info.description = name.as_ptr();
        info.volume.channels = 1;
        info.volume.values[0] = volume;
        info.n_ports = pointers.len() as u32;
        info.ports = pointers.as_mut_ptr();
        with(&info)
    }

    /// The server's answer to an older volume does not move the slider back
    /// under the finger; one set elsewhere moves it.
    #[test]
    fn the_shells_own_volume_is_newer_than_the_servers() {
        for (sending, shown) in [(true, 80), (false, 60)] {
            let mut shared = Shared {
                sending,
                default_sink: Some("speakers".into()),
                sinks: vec![said(c"speakers", &[true], 80)],
                default_source: None,
                sources: Vec::new(),
                gathering_sources: None,
                bluetooth_cards: Vec::new(),
                context: ptr::null_mut(),
                ready: true,
                failed: false,
                gathering: None,
                again: false,
                changed: false,
                waiting: None,
            };
            with_info(c"speakers", &[true], 60, |info| {
                // SAFETY: as libpulse calls it.
                unsafe {
                    sink_changed(ptr::null_mut(), info, 0, (&raw mut shared).cast());
                }
            });
            assert_eq!(shared.sinks[0].volume.values[0], shown, "{sending}");
        }
    }

    #[test]
    fn an_empty_jack_is_no_output() {
        let speakers = said(c"speakers", &[true], 1);
        let sinks = [
            speakers.clone(),
            said(c"headphones", &[false], 1),
            said(c"both", &[false, false], 1),
            said(c"network", &[], 1),
        ];
        let (outputs, chosen) = listed(&sinks, Some(&speakers.name));
        let labels: Vec<_> = outputs.iter().map(|o| o.label.as_str()).collect();
        assert_eq!(labels, ["speakers", "network"]);
        assert_eq!(chosen, Some(0));
    }

    #[test]
    fn a_bluetooth_sink_names_its_device() {
        let pods = Some("30_0E_43_3A_DD_2B".to_owned());
        assert_eq!(bluetooth_address("bluez_output.30_0E_43_3A_DD_2B.1"), pods);
        assert_eq!(bluetooth_address("bluez_input.30:0E:43:3A:DD:2B"), pods);
        assert_eq!(bluetooth_address("alsa_output.pci-0000_00_1f.3"), None);
    }

    /// Bluetooth headphones play as they connect; nothing else takes the
    /// sound away from the output chosen.
    #[test]
    fn bluetooth_headphones_play_as_they_come() {
        let mut cards = Vec::new();
        let airpods = "bluez_output.30_0E_43_3A_DD_2B.1";
        assert!(follows(airpods, 7, &mut cards));
        // A profile changed: a new sink of the same card.
        assert!(!follows(airpods, 7, &mut cards));
        assert!(!follows(
            "alsa_output.usb-bestechnic_EDIFIER_M60-00.analog-stereo",
            3,
            &mut cards
        ));
        assert!(!follows("bluez_input.30:0E:43:3A:DD:2B", 8, &mut cards));
        // Gone (their card removed) and back.
        cards.retain(|&c| c != 7);
        assert!(follows(airpods, 7, &mut cards));
    }

    #[test]
    fn names_say_the_device() {
        assert_eq!(plain("EDIFIER M60 Analog Stereo"), "EDIFIER M60");
        assert_eq!(
            plain("Corsair ST100 Headset Output Mono"),
            "Corsair ST100 Headset Output"
        );
        assert_eq!(plain("USB Audio S/PDIF Output"), "USB Audio S/PDIF Output");
        assert_eq!(plain("Mono"), "Mono");
    }
}
