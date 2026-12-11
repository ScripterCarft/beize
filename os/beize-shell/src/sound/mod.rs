//! Sound in the control center (ADR 0035 §5): the default output's volume
//! and mute, and which output plays – over libpulse to `pipewire-pulse`, the
//! way GNOME Shell (libgvc) and KDE (plasma-pa) go. Nothing of the sound
//! passes the shell, only commands.
//!
//! libpulse runs on the shell's loop (`mainloop`), with no thread and no
//! timer of the shell's. At the start the shell reads the server and every
//! sink once; then it hears what changed (a subscription to sinks and the
//! server) and asks for that alone – the one sink by its index, as libgvc
//! does –, and a sink removed goes by its index. An output is a sink, or
//! each port of a sink that has several (speakers and headphones of one
//! card), as GNOME lists them; a port with nothing plugged in is none.
//!
//! The volume while a finger drags it: each new value goes out at once, but
//! one at a time – while one is on its way, only the newest waits, and goes
//! when the server answered (an event, not a timer).
//!
//! If the server goes (pipewire-pulse stopped), the shell connects anew – as
//! libgvc does – but only if that connection had been ready: one that fails
//! before is broken (the journal says why), and the shell does not ask in a
//! circle.

mod ffi;
mod mainloop;

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::fmt;
use std::os::fd::RawFd;
use std::ptr;
use std::time::Duration;

use tracing::{info, warn};

pub use mainloop::Wait;

/// A step of the volume keys: 1/16, as macOS' sixteen.
const STEPS: f32 = 16.0;

/// One place sound can go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    /// As the control center says it: the port and its sink, or the sink.
    pub label: String,
    sink: String,
    port: Option<String>,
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
}

/// What libpulse's callbacks change; they get its address.
struct Shared {
    context: *mut ffi::Context,
    ready: bool,
    failed: bool,
    default_sink: Option<String>,
    sinks: Vec<Sink>,
    /// The list being read whole – at the start –, and whether to read it
    /// once more after it (a sink changed meanwhile).
    gathering: Option<Vec<Sink>>,
    again: bool,
    changed: bool,
    /// A volume on its way, and the newest waiting behind it.
    sending: bool,
    waiting: Option<(CString, ffi::Cvolume)>,
}

/// The connection to the sound server.
pub struct Sound {
    shared: Box<Shared>,
    /// After the context: it uses the loop until it is gone.
    mainloop: mainloop::Mainloop,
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
                gathering: None,
                again: false,
                changed: false,
                sending: false,
                waiting: None,
            }),
            mainloop: mainloop::Mainloop::new(),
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
                warn!("sound: pa_context_new failed");
                self.shared.failed = true;
                return;
            }
            self.shared.context = context;
            self.shared.ready = false;
            self.shared.failed = false;
            ffi::pa_context_set_state_callback(context, Some(state_changed), shared.cast());
            ffi::pa_context_set_subscribe_callback(context, Some(subscribed), shared.cast());
            if ffi::pa_context_connect(context, ptr::null(), ffi::CONTEXT_NOFAIL, ptr::null()) < 0 {
                warn!("sound: connecting: {}", error(context));
                self.shared.failed = true;
            }
        }
    }

    /// The descriptors to wait on this turn.
    pub fn watches(&mut self) -> Vec<(RawFd, Wait)> {
        self.mainloop.watches()
    }

    /// How long the turn may wait for libpulse.
    pub fn timeout(&self) -> Option<Duration> {
        self.mainloop.timeout()
    }

    /// After the turn's wait, with which of `watches` are ready: libpulse
    /// handles what came; a connection that ended after it had worked is
    /// made anew.
    pub fn dispatch(&mut self, ready: &[usize]) {
        self.mainloop.dispatch(ready);
        if self.shared.failed && !self.shared.context.is_null() {
            let worked = self.shared.ready;
            self.disconnect();
            self.shared.changed = true;
            if worked {
                warn!("sound: the server went; connecting anew");
                self.connect();
            } else {
                warn!("sound: the server cannot be reached");
            }
        }
    }

    /// The control center opens: a server that could not be reached is
    /// tried again.
    pub fn again(&mut self) {
        if self.shared.context.is_null() {
            info!("sound: trying the server again");
            self.connect();
        }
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
        shared.gathering = None;
        shared.sending = false;
        shared.waiting = None;
    }

    /// The sound now, once it changed since the last asked: `Some(None)`
    /// when there is none (no server, no output).
    pub fn take_changed(&mut self) -> Option<Option<Now>> {
        if !std::mem::take(&mut self.shared.changed) {
            return None;
        }
        Some(self.now())
    }

    fn now(&self) -> Option<Now> {
        let default = self.default()?;
        let (outputs, chosen) = listed(&self.shared.sinks, default);
        // SAFETY: a valid volume.
        let max = unsafe { ffi::pa_cvolume_max(&default.volume) };
        Some(Now {
            volume: (max as f32 / ffi::VOLUME_NORM as f32).min(1.0),
            muted: default.muted,
            outputs,
            chosen,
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
    pub fn key(&mut self, key: beize_ui::VolumeKey) {
        let Some(now) = self.now() else {
            return;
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
        if (*shared).gathering.is_some() {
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
    }
}

/// One sink, after it changed or came: in its place, or added. Unchanged –
/// the answer to the shell's own volume, already shown – it is nothing new.
unsafe extern "C" fn sink_changed(
    _: *mut ffi::Context,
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
                sinks.push(sink);
                (*shared).changed = true;
            }
        }
    }
}

/// The outputs to choose from, and which plays: a sink, or each of its
/// ports if it has several; nothing plugged in, none (ADR 0035 §5).
fn listed(sinks: &[Sink], default: &Sink) -> (Vec<Output>, Option<usize>) {
    let mut outputs = Vec::new();
    let mut chosen = None;
    for sink in sinks.iter().filter(|s| !s.unplugged) {
        if sink.ports.len() <= 1 {
            if sink.name == default.name {
                chosen = Some(outputs.len());
            }
            outputs.push(Output {
                label: sink.description.clone(),
                sink: sink.name.clone(),
                port: None,
            });
            continue;
        }
        for (port, description) in &sink.ports {
            if sink.name == default.name && sink.active_port.as_ref() == Some(port) {
                chosen = Some(outputs.len());
            }
            outputs.push(Output {
                label: format!("{description} – {}", sink.description),
                sink: sink.name.clone(),
                port: Some(port.clone()),
            });
        }
    }
    (outputs, chosen)
}

/// Asks for the default sink, then all sinks; once more after the answer
/// if something changed meanwhile.
///
/// # Safety
/// `shared` is the live box of a ready context.
unsafe fn gather(shared: *mut Shared) {
    // SAFETY: the caller's.
    unsafe {
        if (*shared).gathering.is_some() {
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
        }
        unref(ffi::pa_context_get_sink_info_list(
            context,
            Some(sink_info),
            shared.cast(),
        ));
    }
}

unsafe extern "C" fn sink_info(
    _: *mut ffi::Context,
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
            (*shared).changed = true;
            if (*shared).again {
                gather(shared);
            }
            return;
        }
        if info.is_null() {
            return;
        }
        if let (Some(sink), Some(gathering)) = (sink_of(&*info), &mut (*shared).gathering) {
            gathering.push(sink);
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
                ports.push((name, description));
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
        description: text(info.description).unwrap_or_else(|| name.clone()),
        name,
        volume: info.volume,
        muted: info.mute != 0,
        ports,
        active_port,
        unplugged,
    })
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

    #[test]
    fn says_the_sound() {
        let now = Now {
            volume: 0.75,
            muted: false,
            outputs: vec![output("Speakers"), output("HDMI")],
            chosen: Some(1),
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
        let (outputs, chosen) = listed(&sinks, &speakers);
        let labels: Vec<_> = outputs.iter().map(|o| o.label.as_str()).collect();
        assert_eq!(labels, ["speakers", "network"]);
        assert_eq!(chosen, Some(0));
    }
}
