//! The compositor's state and the Wayland protocols it serves: surfaces
//! (wl_compositor, wl_shm, linux-dmabuf), the seat, the screen as
//! wl_output, copy and paste (wl_data_device), windows (xdg-shell,
//! `shell`) with their frames (xdg-decoration, `decorations`), the
//! shell's panels (wlr-layer-shell, `layers`) and its list of windows
//! (beize-shell-v1, `shell_v1`), cropped and scaled surfaces (viewporter),
//! windows that ask to become active (xdg-activation, `activation`) and
//! surfaces that keep the screen on (idle-inhibit, `idle`) and explicit
//! synchronisation (linux-drm-syncobj, `syncobj`).
//!
//! Drawing follows the screen, not the clients: any change marks the
//! screen for a redraw at the deadline of the next vblank (`schedule`),
//! which draws all changes until then at once, and clients hear "frame
//! done" when their frame is on the screen (its vblank) – a client draws
//! at most as often as the screen shows. With nothing to draw, they hear
//! it one refresh later.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::drm::{DrmEvent, DrmNode};
use smithay::backend::renderer::ImportDma;
use smithay::backend::renderer::element::RenderElementStates;
use smithay::backend::renderer::element::memory::MemoryRenderBufferRenderElement;
use smithay::backend::renderer::element::{Id, Kind};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::backend::renderer::utils::{on_commit_buffer_handler, with_renderer_surface_state};
use smithay::backend::session::Session;
use smithay::backend::session::libseat::LibSeatSession;
use smithay::desktop::utils::{
    OutputPresentationFeedback, send_frames_surface_tree,
    surface_presentation_feedback_flags_from_states, take_presentation_feedback_surface_tree,
};
use smithay::desktop::{
    LayerSurface, PopupGrab, PopupManager, PopupUngrabStrategy, Space, Window,
    find_popup_root_surface, layer_map_for_output,
};
use smithay::input::keyboard::{KeyboardHandle, Keycode, LedState, XkbConfig};
use smithay::input::pointer::{CursorIcon, CursorImageStatus};
use smithay::input::{Seat, SeatHandler, SeatState};
use smithay::output::{
    Mode as OutputMode, Output as WlOutput, PhysicalProperties, Scale as OutputScale, Subpixel,
};
use smithay::reexports::calloop::channel::{self, Sender};
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::{
    Interest, LoopHandle, LoopSignal, Mode, PostAction, RegistrationToken,
};
use smithay::reexports::input::Libinput;
use smithay::reexports::wayland_protocols::wp::presentation_time::server::wp_presentation_feedback;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::{
    ResizeEdge, WmCapabilities,
};
use smithay::reexports::wayland_server::backend::{
    ClientData, ClientId, DisconnectReason, GlobalId, ObjectId,
};
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_callback::WlCallback;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Client, DisplayHandle, Resource};
use smithay::utils::{
    Clock, ClockSource, Logical, Monotonic, Physical, Point, Rectangle, SERIAL_COUNTER, Scale,
    Serial, Size, Transform,
};
use smithay::wayland::buffer::BufferHandler;
use smithay::wayland::commit_timing::CommitTimingManagerState;
use smithay::wayland::compositor::{
    Barrier, CompositorClientState, CompositorHandler, CompositorState, SurfaceAttributes,
    SurfaceData, TraversalAction, get_parent, is_sync_subsurface, with_surface_tree_downward,
};
use smithay::wayland::cursor_shape::CursorShapeManagerState;
use smithay::wayland::dmabuf::{
    DmabufFeedbackBuilder, DmabufGlobal, DmabufHandler, DmabufState, ImportNotifier,
};
use smithay::wayland::drm_syncobj::{DrmSyncobjHandler, DrmSyncobjState, supports_syncobj_eventfd};
use smithay::wayland::fifo::{FifoBarrierCachedState, FifoManagerState};
use smithay::wayland::fractional_scale::FractionalScaleManagerState;
use smithay::wayland::idle_inhibit::{IdleInhibitHandler, IdleInhibitManagerState};
use smithay::wayland::idle_notify::{IdleNotifierHandler, IdleNotifierState};
use smithay::wayland::output::{OutputHandler, OutputManagerState};
use smithay::wayland::pointer_constraints::PointerConstraintsState;
use smithay::wayland::presentation::{PresentationState, Refresh};
use smithay::wayland::relative_pointer::RelativePointerManagerState;
use smithay::wayland::security_context::SecurityContextState;
use smithay::wayland::selection::SelectionHandler;
use smithay::wayland::selection::data_device::{
    ClientDndGrabHandler, DataDeviceHandler, DataDeviceState, ServerDndGrabHandler,
    set_data_device_focus,
};
use smithay::wayland::selection::ext_data_control::DataControlState;
use smithay::wayland::shell::wlr_layer::{Layer, WlrLayerShellState};
use smithay::wayland::shell::xdg::XdgShellState;
use smithay::wayland::shell::xdg::decoration::XdgDecorationState;
use smithay::wayland::shm::{ShmHandler, ShmState};
use smithay::wayland::tablet_manager::TabletSeatHandler;
use smithay::wayland::viewporter::ViewporterState;
use smithay::wayland::xdg_activation::XdgActivationState;
use smithay::wayland::xdg_foreign::XdgForeignState;
use smithay::{
    delegate_commit_timing, delegate_compositor, delegate_cursor_shape, delegate_data_device,
    delegate_dmabuf, delegate_drm_syncobj, delegate_fifo, delegate_fractional_scale,
    delegate_idle_inhibit, delegate_idle_notify, delegate_output, delegate_presentation,
    delegate_seat, delegate_shm, delegate_viewporter, delegate_xdg_decoration, delegate_xdg_shell,
};
use tracing::{error, info, warn};

use crate::animation::{Animations, Picture};
use crate::backdrop::{Appearance, Backdrop, LiveGlass};
use crate::cursor::Cursor;
use crate::decorations::{Decorations, Hit};
use crate::error::{Context, Error, Result, error};
use crate::gpu::{self, Change, Gpu};
use crate::gpu_events::{self, GpuEvent};
use crate::idle::{Idle, Woken};
use crate::keyboard::Layout;
use crate::layers::{Side, side};
use crate::miniature::Miniatures;
use crate::opening::{Opening, Veil};
use crate::output::{FLIP_TIMEOUT, Frame, Info, Moved};
use crate::pacing::Parts;
use crate::render::{Share, VkTexture};
use crate::sandbox::Sandboxed;
use crate::scene::{self, Element};
use crate::syncobj::{self, Holds};
use crate::trust::Program;
use smithay::backend::renderer::element::texture::TextureBuffer;

mod clipboard;
mod focus;
mod frame;
mod handlers;
mod idle;
mod pasting;
mod pictures;
mod session;

/// Key repeat: GNOME's defaults (500 ms, then every 30 ms) until Beize's
/// settings offer a choice.
const REPEAT_DELAY: i32 = 500;
const REPEAT_RATE: i32 = 33;

/// Surfaces not on the screen hear "frame done" at most this often.
const HIDDEN_FRAMES: Duration = Duration::from_secs(1);
/// The longest wait before a frame is tried again (`retry_frame`).
const FAILED_AT_MOST: Duration = Duration::from_secs(1);
/// How often a run of frames is checked for its end (`Pacing`).
const PACING_CHECK: Duration = Duration::from_millis(500);
/// How long the global of a replaced screen stays, hidden, before it goes:
/// a client may bind it in that moment and must not meet a protocol error
/// (wl_global_remove, as Mutter, wlroots and niri wait).
const GLOBAL_GRACE: Duration = Duration::from_secs(10);

pub struct State {
    pub display: DisplayHandle,
    pub handle: LoopHandle<'static, State>,
    signal: LoopSignal,
    pub session: LibSeatSession,
    pub libinput: Libinput,
    /// libinput knows the seat (`take_input`).
    seated: bool,
    /// The GPU's screens changed while another session was in front
    /// (`rescan`): `activate` asks them.
    screens_changed: bool,

    compositor: CompositorState,
    shm: ShmState,
    dmabuf: DmabufState,
    /// linux-drm-syncobj, if the GPU's driver signals eventfds from
    /// syncobjs (Smithay's condition, as Mutter's).
    syncobj: Option<DrmSyncobjState>,
    pub xdg_shell: XdgShellState,
    _xdg_decoration: XdgDecorationState,
    pub layer_shell: WlrLayerShellState,
    _outputs: OutputManagerState,
    seat_state: SeatState<State>,
    data_device: DataDeviceState,
    /// What the clipboard keeps of an app that ended (`clipboard`).
    clipboard: clipboard::Clipboard,
    /// Which apps may read it.
    pub pasting: pasting::Pasting<clipboard::From, ClientId>,
    _cursor_shape: CursorShapeManagerState,
    _presentation: PresentationState,
    _fifo: FifoManagerState,
    _commit_timing: CommitTimingManagerState,
    _viewporter: ViewporterState,
    _fractional_scale: FractionalScaleManagerState,
    _security_context: SecurityContextState,
    pub data_control: DataControlState,
    /// The connections of the apps in a sandbox, for as long as they are.
    pub sandboxes: Vec<(ClientId, Arc<str>)>,
    pub xdg_foreign: XdgForeignState,
    pub activation: XdgActivationState,
    /// The apps whose window the person waits for (`forward`).
    pub asked: crate::forward::Asked,
    /// What was said of activation tokens that do not count, since the person went on
    /// last (`Asked::times`).
    pub token_refused: (u64, Vec<String>),
    _idle_inhibit: IdleInhibitManagerState,
    pub idle_notifier: IdleNotifierState<State>,
    /// When it was last told of input.
    idle_told: Duration,

    pub seat: Seat<State>,
    pub keyboard: KeyboardHandle<State>,
    /// The keyboards libinput has: their Caps, Num and Scroll Lock lights
    /// follow the keyboard's state (`led_state_changed`), as in niri.
    pub keyboards: Vec<smithay::reexports::input::Device>,
    /// What localed last set (`reload_layout`).
    layout: Layout,
    /// Keys pressed for the compositor (`input`): their release stays with
    /// it too, the window never hears of them.
    pub taken_keys: HashSet<Keycode>,
    pub app_keys: crate::app_keys::AppKeys,
    pub space: Space<Window>,
    /// New windows until their first content places them (`windows`).
    pub unmapped: Vec<Window>,
    /// Minimized and hidden windows, off the screen until the shell brings
    /// them back (`windows`), the one that left last at the end.
    pub off_screen: Vec<Window>,
    /// The shell's view of the windows (`shell_v1`).
    pub shell_windows: crate::shell_v1::ShellWindows,
    pub popups: PopupManager,
    /// The menu holding pointer and keyboard (`shell`), until it ends.
    pub popup_grab: Option<PopupGrab<State>>,
    /// The buttons whose presses the shell's held popup took: their
    /// releases are taken too (`input::button`).
    pub taken_buttons: Vec<u32>,
    /// The press an open menu got, until its button is let go: until then
    /// the pointer is the menu's (`input::held_by_menu`).
    pub menu_press: Option<crate::input::MenuPress>,
    /// Alt+Tab, while it is open (`switcher`).
    pub switcher: Option<crate::switcher::Switcher>,
    /// The overlay with the keyboard, and those below that have it next (`layers`).
    pub overlay_keyboard: crate::layers::Overlays<WlSurface>,
    /// The session is locked, and what is its lock screen (`lock`).
    pub lock: crate::lock::Lock,
    /// The computer goes to sleep, or just woke (`State::sleep_may_come`).
    pub rest: Option<crate::light::Rest>,
    /// The window that had the keyboard as the computer went to sleep or the
    /// screen off (`State::keyboard_rests`).
    pub keyboard_rested: Option<WlSurface>,
    /// Locked, and after a password, the pointer shows once it moves.
    pub pointer_rests: bool,
    /// Back in front after another session (a VT switch): beize-login
    /// hears so once the next frame shows (ADR 0036 §1.4).
    pub shown_again: bool,
    /// The serial of the last key and button event and whose it was: what
    /// entitles a client to a menu that grabs (`shell::grab`).
    pub last_key: Option<(Serial, ClientId)>,
    pub last_release: Option<(Serial, ClientId)>,
    pub last_button: Option<(Serial, ClientId)>,
    /// Frames that failed in a row (`retry_frame`).
    frames_failed: u32,
    /// Every app's handle on the glass, which hears the appearance (`glass`).
    pub glass_managers:
        Vec<beize_protocols::app::server::beize_glass_manager_v1::BeizeGlassManagerV1>,
    /// Where a dragged window would snap to, shown behind it (`windows`).
    snap_preview: Option<Rectangle<i32, Logical>>,
    snap_preview_id: Id,
    snap_preview_commit: CommitCounter,
    /// What the title bars of other apps' windows share (`decorations`).
    decorations: Decorations,
    /// Light or dark (`backdrop`).
    pub appearance: Appearance,
    /// The background and the glass, drawn for the screen's size and the
    /// appearance (`backdrop_for`, numbered by `backdrops`).
    backdrop: Option<Backdrop>,
    /// The other appearance's, drawn and measured ahead for the same size:
    /// switching chooses it instead of drawing (late frames on 0.5.134).
    backdrop_spare: Option<Backdrop>,
    backdrop_for: Option<(Size<i32, Physical>, Scale<f64>, Appearance)>,
    backdrop_retry: Option<Duration>,
    backdrops: u64,
    /// What lies behind live glass, per panel that has it.
    live_glass: Vec<LiveGlass>,
    /// Some of it waits for its turn to be blurred (`scene::live_glass`).
    glass_waits: bool,
    /// The desktop's start (`opening`): when the screen was taken, the
    /// wait for the shell, the black it fades in from.
    opening: Opening,
    /// The picture another session left on the screen, while this one fades
    /// in from it.
    standing: Option<TextureBuffer<VkTexture>>,
    /// Windows opening and closing (ADR 0032).
    pub animations: Animations,
    screen_at: Option<Duration>,
    /// The light of the start, until it went (`light`).
    light: Option<crate::light::Light>,
    /// The computer goes down (`light::Down`).
    pub down: Option<crate::light::Down>,
    veil_id: Id,
    veil_commit: CommitCounter,
    veil_alpha: f32,
    /// The panels as the last frame drew them, and those of a shell that
    /// failed, kept until a new one is ready (`keep_panels`).
    panels_last: Vec<scene::PanelFrame>,
    miniatures: Miniatures,
    kept: Option<Kept>,
    /// The shell's connections tell their end here (`shell_ended`).
    shell_ended: Sender<bool>,
    /// The GPU and its screen: None until the session is first active, as
    /// only then does logind hand out the GPU (a session started on a
    /// background VT waits).
    pub gpu: Option<Gpu>,
    /// The screen for clients; it stays while none is connected, until
    /// another replaces it (ADR 0029 §3).
    pub output: Option<WlOutput>,
    output_global: Option<GlobalId>,
    /// Where the pointer is, on the screen.
    pub pointer: Point<f64, Logical>,
    /// The surface under it and where that lies, as the seat was told last
    /// (`input::follow_pointer`).
    pub pointer_under: Option<(WlSurface, Point<f64, Logical>)>,
    /// The panels shown where they hide (`layers`, `reveal`), and whether
    /// those at the top and the bottom hid when last looked.
    pub revealed: Option<Side>,
    pub hiding: [bool; 2],
    /// The menu bar's colour with a maximized window (`scene::plain_bar`).
    plain_bar: (Id, CommitCounter, Option<(Appearance, f64)>),
    cursor: Cursor,
    /// What an app's drag shows at the pointer, and where to it.
    dragged: Option<(WlSurface, Point<i32, Logical>)>,
    _pointer_constraints: PointerConstraintsState,
    _relative_pointer: RelativePointerManagerState,
    clock: Clock<Monotonic>,
    /// Something on the screen may have changed.
    pub redraw: bool,
    /// All there is to draw is the pointer elsewhere (`pointer_moved`).
    only_pointer: bool,
    /// When the first change since the last frame arrived (`Pacing`).
    changed_at: Option<Duration>,
    /// Draws at the deadline of the next vblank.
    draw_timer: Option<RegistrationToken>,
    /// Ends a measured run of frames once they stop (`Pacing`).
    pacing_timer: Option<RegistrationToken>,
    /// "Frame done" for clients when nothing was drawn.
    frame_timer: Option<RegistrationToken>,
    /// When hidden windows hear "frame done" next (`hidden_tick`).
    hidden_timer: Option<RegistrationToken>,
    /// Watches a commit for its vblank (`watch_flip`).
    flip_watch: Option<RegistrationToken>,
    /// Draws an animated pointer's next frame.
    cursor_timer: Option<RegistrationToken>,
    /// What clients hear once their content shows (`Shown`): that of the
    /// frame waiting for its vblank, and that of commits that changed
    /// nothing on the screen, told at the next vblank or a refresh later.
    presenting: Option<Shown>,
    unchanged: Vec<Shown>,
    /// The buffers synchronised explicitly that frames on the GPU read
    /// (`syncobj`): let go once it finished them.
    holds: Holds,
    /// What the last frame showed, changed or not (the damage tracker's
    /// states); the other surfaces are hidden.
    drawn: RenderElementStates,
    /// When hidden surfaces last heard "frame done".
    hidden_done: Option<Duration>,
    /// The wake of the frame loop for a commit that waits for its time
    /// (`timing`): its number and when.
    pub timed_wake: Option<(u64, Duration)>,
    /// Counts the wakes set, to know the current one by.
    pub timed_wakes: u64,
    /// The time of content the frame on its way took along, and how often
    /// that frame's draw looked for the vblank before it (`release_due`).
    pub timed_due: Option<Duration>,
    pub looked: u32,
    /// When the screen goes off without input (`idle`), and the timer for
    /// it, set while it may.
    idle: Idle,
    idle_timer: Option<RegistrationToken>,
    /// The fade's next step (`Idle::next_step`).
    fade_timer: Option<RegistrationToken>,
    /// Surfaces with an idle inhibitor, once per inhibitor.
    inhibitors: Vec<WlSurface>,
    failure: Option<Error>,
}

/// What a frame drew of clients, told them once it is on the screen: when
/// (wp_presentation), and that they may draw their next frame ("frame
/// done") – a drawn frame's at once (`take_shown`), only a frame that
/// changed nothing keeps them for then.
struct Shown {
    feedback: Option<OutputPresentationFeedback>,
    callbacks: Vec<WlCallback>,
    /// What the next commits wait for (wp_fifo), with their client.
    fifo: Vec<(Barrier, Option<Client>)>,
}

#[derive(Default)]
pub struct ClientState {
    pub compositor: CompositorClientState,
    /// The client is Beize's shell (`trust`): it may draw panels.
    pub shell: bool,
    /// Or its lock screen (`lock`), which may too.
    pub lock: bool,
    /// The shell said its panels are drawn (`beize_shell_v1.ready`).
    pub ready: AtomicBool,
    /// The app whose sandbox it is in (`sandbox`).
    pub sandboxed: Option<Sandboxed>,
    /// Its pictures on the GPU.
    pictures: Share,
    /// Where the shell's end is told, with whether it was ready
    /// (`State::shell_ended`).
    ended: Option<Sender<bool>>,
}

/// The share of the GPU's pictures `client` has.
pub fn share(client: &Client) -> Option<Share> {
    Some(client.get_data::<ClientState>()?.pictures.clone())
}

/// `client` handed over more pictures than one app may ([`Share`]): it is
/// ended, as one that breaks the protocol.
pub fn holds_too_much(client: &Client, display: &DisplayHandle) {
    let pid = client.get_credentials(display).map_or(0, |c| c.pid);
    warn!("ended process {pid}: it holds more pictures than one app may");
    // On its first object, for want of its wl_display: a client only ended
    // hears no reason.
    let handle = display.backend_handle();
    let mut first: Option<ObjectId> = None;
    let _ = handle.with_all_objects_for(client.id(), |object| {
        if first
            .as_ref()
            .is_none_or(|first| object.protocol_id() < first.protocol_id())
        {
            first = Some(object);
        }
    });
    if let Some(first) = first {
        // wl_display.error.no_memory (wayland.xml)
        handle.post_error(first, 2, c"too many buffers at once".into());
    }
}

impl ClientState {
    /// The shell or the lock screen: Beize's own surfaces, not an app's.
    pub fn beizes(&self) -> bool {
        self.shell || self.lock
    }
}

impl State {
    pub fn new(
        display: DisplayHandle,
        handle: LoopHandle<'static, State>,
        signal: LoopSignal,
        session: LibSeatSession,
        libinput: Libinput,
    ) -> Result<State> {
        let mut seat_state = SeatState::new();
        let mut seat = seat_state.new_wl_seat(&display, session.seat());
        let layout = Layout::current();
        let keyboard = match seat.add_keyboard(layout.xkb(), REPEAT_DELAY, REPEAT_RATE) {
            Ok(keyboard) => {
                info!("keyboard layout {layout}");
                keyboard
            }
            Err(e) => {
                warn!("keyboard layout {layout}: {e}; using XKB's default");
                seat.add_keyboard(XkbConfig::default(), REPEAT_DELAY, REPEAT_RATE)
                    .context("keyboard")?
            }
        };
        seat.add_pointer();
        let (shell_ended, ends) = channel::channel();
        handle
            .insert_source(ends, |event, _, state| {
                if let channel::Event::Msg(ready) = event {
                    state.shell_ended(ready);
                }
            })
            .map_err(|e| error(format!("the shell's end: {}", e.error)))?;
        crate::login::follow_shell(shell_ended.clone());
        let clock = Clock::<Monotonic>::new();
        let idle = Idle::from_environment(clock.now().into());
        match idle.after() {
            Some(after) => info!(
                "the screen goes off after {} s without input",
                after.as_secs()
            ),
            None => info!("the screen stays on without input"),
        }
        crate::glass::offer(&display);
        crate::app_menu::offer(&display);
        Ok(State {
            compositor: CompositorState::new::<State>(&display),
            shm: ShmState::new::<State>(&display, Vec::new()),
            dmabuf: DmabufState::new(),
            syncobj: None,
            // No window menu: an app would ask for one that never comes.
            xdg_shell: XdgShellState::new_with_capabilities::<State>(
                &display,
                [
                    WmCapabilities::Fullscreen,
                    WmCapabilities::Maximize,
                    WmCapabilities::Minimize,
                ],
            ),
            _xdg_decoration: XdgDecorationState::new::<State>(&display),
            // Other clients do not even see the global.
            layer_shell: WlrLayerShellState::new_with_filter::<State, _>(&display, |client| {
                client
                    .get_data::<ClientState>()
                    .is_some_and(ClientState::beizes)
            }),
            _outputs: OutputManagerState::new_with_xdg_output::<State>(&display),
            data_device: DataDeviceState::new::<State>(&display),
            clipboard: clipboard::Clipboard::default(),
            pasting: pasting::Pasting::default(),
            // Apps name their pointer's image (`cursor`).
            _cursor_shape: CursorShapeManagerState::new::<State>(&display),
            // When a frame showed, for video and games (Mesa's Vulkan
            // present wait, GTK, mpv), on the clock of the vblank times.
            _presentation: PresentationState::new::<State>(&display, Monotonic::ID as u32),
            // Commits that wait for the last one to show, or for their time
            // (`timing`).
            _fifo: FifoManagerState::new::<State>(&display),
            _commit_timing: CommitTimingManagerState::new::<State>(&display),
            // Video players and browsers crop and scale their buffers;
            // Smithay applies it to what a surface shows (its view).
            _viewporter: ViewporterState::new::<State>(&display),
            // Apps draw at the screen's scale (ADR 0034 §5): told it per
            // surface (`tell_scale`).
            _fractional_scale: FractionalScaleManagerState::new::<State>(&display),
            // A sandboxed app's connection (`sandbox`).
            _security_context: crate::sandbox::offer(&display),
            data_control: crate::sandbox::offer_clipboard(&display),
            sandboxes: Vec::new(),
            xdg_foreign: XdgForeignState::new::<State>(&display),
            activation: XdgActivationState::new::<State>(&display),
            asked: crate::forward::Asked::default(),
            token_refused: (0, Vec::new()),
            // Video players and presentations keep the screen on (`idle`).
            _idle_inhibit: IdleInhibitManagerState::new::<State>(&display),
            // Apps that do something when nobody is there: 1Password locks.
            idle_notifier: IdleNotifierState::new(&display, handle.clone()),
            idle_told: Duration::ZERO,
            seat_state,
            seat,
            keyboard,
            keyboards: Vec::new(),
            layout,
            taken_keys: HashSet::new(),
            app_keys: crate::app_keys::AppKeys::read(),
            space: Space::default(),
            unmapped: Vec::new(),
            off_screen: Vec::new(),
            shell_windows: crate::shell_v1::ShellWindows::new(&display),
            popups: PopupManager::default(),
            popup_grab: None,
            taken_buttons: Vec::new(),
            menu_press: None,
            switcher: None,
            overlay_keyboard: crate::layers::Overlays::default(),
            lock: crate::lock::unlocked(),
            rest: None,
            keyboard_rested: None,
            pointer_rests: false,
            shown_again: false,
            last_key: None,
            last_release: None,
            last_button: None,
            frames_failed: 0,
            glass_managers: Vec::new(),
            snap_preview: None,
            snap_preview_id: Id::new(),
            snap_preview_commit: CommitCounter::default(),
            decorations: Decorations::default(),
            appearance: Appearance::chosen(),
            backdrop: None,
            backdrop_spare: None,
            backdrop_for: None,
            backdrop_retry: None,
            backdrops: 0,
            live_glass: Vec::new(),
            glass_waits: false,
            opening: Opening::Waiting { shell: false },
            standing: None,
            animations: Animations::from_environment(),
            screen_at: None,
            light: crate::login::greeter().then(crate::light::Light::new),
            down: None,
            veil_id: Id::new(),
            veil_commit: CommitCounter::default(),
            veil_alpha: 1.0,
            panels_last: Vec::new(),
            miniatures: Miniatures::default(),
            kept: None,
            shell_ended,
            gpu: None,
            output: None,
            output_global: None,
            pointer: Point::default(),
            pointer_under: None,
            revealed: None,
            hiding: [false; 2],
            plain_bar: (Id::new(), CommitCounter::default(), None),
            cursor: Cursor::new(crate::login::greeter()),
            dragged: None,
            _pointer_constraints: PointerConstraintsState::new::<State>(&display),
            _relative_pointer: RelativePointerManagerState::new::<State>(&display),
            clock,
            redraw: false,
            only_pointer: false,
            changed_at: None,
            draw_timer: None,
            pacing_timer: None,
            frame_timer: None,
            hidden_timer: None,
            flip_watch: None,
            cursor_timer: None,
            presenting: None,
            unchanged: Vec::new(),
            holds: Holds::default(),
            drawn: RenderElementStates::default(),
            hidden_done: None,
            timed_wake: None,
            timed_wakes: 0,
            timed_due: None,
            looked: 0,
            idle,
            idle_timer: None,
            fade_timer: None,
            inhibitors: Vec::new(),
            failure: None,
            display,
            handle,
            signal,
            session,
            libinput,
            seated: false,
            screens_changed: false,
        })
    }

    /// Ends the compositor with `e`.
    pub fn fail(&mut self, e: Error) {
        self.failure = Some(e);
        self.signal.stop();
    }

    pub fn failure(&mut self) -> Option<Error> {
        self.failure.take()
    }

    /// The screen's area.
    pub fn screen_area(&self) -> Rectangle<i32, Logical> {
        self.output
            .as_ref()
            .and_then(|o| self.space.output_geometry(o))
            .unwrap_or_default()
    }

    /// What the panels leave of the screen for windows.
    pub fn window_area(&self) -> Rectangle<i32, Logical> {
        // A failed shell's panels keep their room (`keep_panels`).
        if let Some(kept) = &self.kept {
            return kept.area;
        }
        let screen = self.screen_area();
        let Some(output) = &self.output else {
            return screen;
        };
        let mut area = layer_map_for_output(output).non_exclusive_zone();
        area.loc += screen.loc;
        area
    }

    /// What a maximized window fills: the window area and the dock's strip
    /// below it, out of which the dock goes (`layers`).
    pub fn maximized_area(&self) -> Rectangle<i32, Logical> {
        let (mut area, screen) = (self.window_area(), self.screen_area());
        area.size.h = screen.loc.y + screen.size.h - area.loc.y;
        area
    }

    /// Something on the screen changed; it is drawn at the deadline of the
    /// next vblank.
    pub fn changed(&mut self) {
        self.only_pointer = false;
        self.draw_soon();
    }

    /// Only the pointer is elsewhere (`pointer_alone`).
    pub fn pointer_moved(&mut self) {
        // Something else is to be drawn already: it takes the pointer along.
        self.only_pointer |= !self.redraw;
        self.draw_soon();
    }

    /// The next frame is drawn, whatever asked for it.
    fn redraw_all(&mut self) {
        self.redraw = true;
        self.only_pointer = false;
    }

    fn draw_soon(&mut self) {
        self.redraw = true;
        if self.changed_at.is_none() {
            self.changed_at = Some(self.clock.now().into());
        }
        self.schedule_render();
    }

    pub fn now(&self) -> Duration {
        self.clock.now().into()
    }

    /// The screen's scale (ADR 0034): pixels per logical point, from its
    /// output; 1 without one.
    pub fn scale(&self) -> Scale<f64> {
        let factor = self
            .output
            .as_ref()
            .map_or(1.0, |o| o.current_scale().fractional_scale());
        Scale::from(factor)
    }

    /// Whether a screen shows what is drawn.
    pub fn shows(&self) -> bool {
        self.gpu.as_ref().is_some_and(Gpu::shows)
    }

    /// The time between two vblanks; without a screen, 16 ms.
    pub fn refresh(&self) -> Duration {
        self.gpu
            .as_ref()
            .and_then(Gpu::refresh)
            .unwrap_or(Duration::from_millis(16))
    }

    /// The strip of the panels kept of a shell that failed along `edge`; None
    /// with none kept.
    pub fn kept_band(&self, edge: crate::layers::Side) -> Option<Option<Rectangle<i32, Logical>>> {
        self.kept.as_ref().map(|kept| kept.bands[edge as usize])
    }

    /// The input clock now, in milliseconds as input events carry it.
    pub fn time_msec(&self) -> u32 {
        Duration::from(self.clock.now()).as_millis() as u32
    }
}

/// The panels of a shell that failed, as the last frame drew them, and the
/// room they left for windows (`State::keep_panels`).
struct Kept {
    panels: Vec<scene::PanelFrame>,
    area: Rectangle<i32, Logical>,
    /// Their strips along the top and the bottom edge (`State::band`).
    bands: [Option<Rectangle<i32, Logical>>; 2],
    since: Duration,
}

/// Inserts a client that connected to the socket, knowing whether it is
/// the shell (`trust`), or to that of `sandboxed`'s sandbox: then it is an
/// app, whatever else.
pub fn insert_client(
    state: &mut State,
    stream: std::os::unix::net::UnixStream,
    sandboxed: Option<Sandboxed>,
) -> Option<ClientId> {
    let program = if sandboxed.is_some() {
        Program::App
    } else {
        crate::trust::program(&stream).unwrap_or_else(|e| {
            warn!("which program a client is: {e}");
            Program::App
        })
    };
    let shell = program == Program::Shell;
    let lock = program == Program::Lock;
    if shell {
        info!("the shell connected");
    }
    if lock {
        info!("the lock screen connected");
    }
    let data = ClientState {
        shell,
        lock,
        sandboxed,
        ended: shell.then(|| state.shell_ended.clone()),
        ..ClientState::default()
    };
    match state.display.insert_client(stream, Arc::new(data)) {
        Ok(client) => {
            if lock {
                state.lock_screen_connected(client.id());
            }
            Some(client.id())
        }
        Err(e) => {
            warn!("a client could not connect: {e}");
            None
        }
    }
}

/// Whether `surface` is the shell's or the lock screen's.
fn is_shells(surface: Option<&WlSurface>) -> bool {
    surface
        .and_then(|surface| surface.client())
        .and_then(|c| c.get_data::<ClientState>().map(ClientState::beizes))
        .unwrap_or(false)
}

/// A popup that grows out of its button had its first content
/// (`grown_committed`).
struct Grown;

/// A window drawn into a picture of its own as it shows (`window_picture`):
/// its app, the picture, its shadow if apart, its buffers kept until the
/// picture is drawn, the windows behind it.
struct WindowShot {
    app: String,
    picture: Picture,
    shadow: Option<crate::corners::Shadow>,
    kept: Vec<syncobj::Held>,
    behind: Vec<Window>,
}
