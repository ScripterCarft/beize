//! The few calls of libpulse the shell makes (ADR 0035 §5), as its headers
//! (`pulse/*.h`, PulseAudio 17) declare them. A struct here mirrors the C
//! struct up to the last field read, in order: libpulse hands pointers to
//! its own, and only the prefix is ever looked at.

use std::ffi::{c_char, c_int, c_void};

/// `pa_volume_t` of 100 %, unamplified (`volume.h`).
pub const VOLUME_NORM: u32 = 0x10000;
/// `PA_CHANNELS_MAX` (`sample.h`).
const CHANNELS_MAX: usize = 32;

/// `pa_context_state_t` (`def.h`).
pub const CONTEXT_READY: c_int = 4;
pub const CONTEXT_FAILED: c_int = 5;
pub const CONTEXT_TERMINATED: c_int = 6;
/// `PA_CONTEXT_NOFLAGS`: no `NOFAIL` – with it libpulse would wait for the
/// server to announce itself on D-Bus, which one started by its socket
/// never does; a connection that fails is made again by `Retry`.
pub const CONTEXT_NOFLAGS: c_int = 0;
/// `pa_subscription_mask_t`: sinks, sources and the server (its defaults).
/// Not cards: a jack plugged in changes its device's route, and
/// pipewire-pulse then reports the sink or source of that route as changed
/// too (`manager.c`, `device_event_param`).
pub const SUBSCRIPTION_MASK: c_int = 0x0001 | 0x0002 | 0x0080 | 0x0200;
/// `pa_subscription_event_type_t`: which facility, and what happened.
pub const FACILITY_MASK: c_int = 0x000F;
pub const FACILITY_SINK: c_int = 0x0000;
pub const FACILITY_SOURCE: c_int = 0x0001;
pub const FACILITY_SERVER: c_int = 0x0007;
pub const FACILITY_CARD: c_int = 0x0009;
pub const TYPE_MASK: c_int = 0x0030;
pub const TYPE_REMOVE: c_int = 0x0020;
/// `PA_PORT_AVAILABLE_NO`: nothing is plugged into the jack.
pub const PORT_AVAILABLE_NO: c_int = 1;
/// `PA_INVALID_INDEX`: a source that is no sink's monitor has it there.
pub const INVALID_INDEX: u32 = u32::MAX;

#[repr(C)]
pub struct Context {
    _private: [u8; 0],
}
#[repr(C)]
pub struct Operation {
    _private: [u8; 0],
}

/// `pa_cvolume`: a volume per channel.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cvolume {
    pub channels: u8,
    pub values: [u32; CHANNELS_MAX],
}

/// `pa_sample_spec`.
#[repr(C)]
pub struct SampleSpec {
    format: c_int,
    rate: u32,
    channels: u8,
}

/// `pa_channel_map`.
#[repr(C)]
pub struct ChannelMap {
    channels: u8,
    map: [c_int; CHANNELS_MAX],
}

/// `pa_sink_port_info`, up to `available`; `pa_source_port_info` is the
/// same.
#[repr(C)]
pub struct SinkPortInfo {
    pub name: *const c_char,
    pub description: *const c_char,
    priority: u32,
    pub available: c_int,
}

/// `pa_sink_info`, up to `active_port`. `pa_source_info` has the same
/// fields of the same types in the same order; there `monitor` is
/// `monitor_of_sink`, the sink a monitor source listens to.
#[repr(C)]
pub struct SinkInfo {
    pub name: *const c_char,
    pub index: u32,
    pub description: *const c_char,
    sample_spec: SampleSpec,
    channel_map: ChannelMap,
    owner_module: u32,
    pub volume: Cvolume,
    pub mute: c_int,
    pub monitor: u32,
    monitor_source_name: *const c_char,
    latency: u64,
    driver: *const c_char,
    flags: c_int,
    pub proplist: *mut c_void,
    configured_latency: u64,
    base_volume: u32,
    state: c_int,
    n_volume_steps: u32,
    pub card: u32,
    pub n_ports: u32,
    pub ports: *mut *mut SinkPortInfo,
    pub active_port: *mut SinkPortInfo,
}

/// `pa_server_info`, up to `default_source_name`.
#[repr(C)]
pub struct ServerInfo {
    user_name: *const c_char,
    host_name: *const c_char,
    server_version: *const c_char,
    server_name: *const c_char,
    sample_spec: SampleSpec,
    pub default_sink_name: *const c_char,
    pub default_source_name: *const c_char,
}

pub type StateCb = unsafe extern "C" fn(*mut Context, *mut c_void);
pub type SubscribeCb = unsafe extern "C" fn(*mut Context, c_int, u32, *mut c_void);
pub type ServerInfoCb = unsafe extern "C" fn(*mut Context, *const ServerInfo, *mut c_void);
pub type SinkInfoCb = unsafe extern "C" fn(*mut Context, *const SinkInfo, c_int, *mut c_void);
pub type SuccessCb = unsafe extern "C" fn(*mut Context, c_int, *mut c_void);

#[link(name = "pulse")]
unsafe extern "C" {
    pub fn pa_context_new(api: *mut c_void, name: *const c_char) -> *mut Context;
    pub fn pa_context_unref(c: *mut Context);
    pub fn pa_context_connect(
        c: *mut Context,
        server: *const c_char,
        flags: c_int,
        api: *const c_void,
    ) -> c_int;
    pub fn pa_context_disconnect(c: *mut Context);
    pub fn pa_proplist_gets(p: *const c_void, key: *const c_char) -> *const c_char;
    pub fn pa_context_get_state(c: *const Context) -> c_int;
    pub fn pa_context_set_state_callback(c: *mut Context, cb: Option<StateCb>, ud: *mut c_void);
    pub fn pa_context_set_subscribe_callback(
        c: *mut Context,
        cb: Option<SubscribeCb>,
        ud: *mut c_void,
    );
    pub fn pa_context_subscribe(
        c: *mut Context,
        mask: c_int,
        cb: Option<SuccessCb>,
        ud: *mut c_void,
    ) -> *mut Operation;
    pub fn pa_context_get_server_info(
        c: *mut Context,
        cb: Option<ServerInfoCb>,
        ud: *mut c_void,
    ) -> *mut Operation;
    pub fn pa_context_get_sink_info_by_index(
        c: *mut Context,
        index: u32,
        cb: Option<SinkInfoCb>,
        ud: *mut c_void,
    ) -> *mut Operation;
    pub fn pa_context_get_sink_info_list(
        c: *mut Context,
        cb: Option<SinkInfoCb>,
        ud: *mut c_void,
    ) -> *mut Operation;
    pub fn pa_context_get_source_info_by_index(
        c: *mut Context,
        index: u32,
        cb: Option<SinkInfoCb>,
        ud: *mut c_void,
    ) -> *mut Operation;
    pub fn pa_context_get_source_info_list(
        c: *mut Context,
        cb: Option<SinkInfoCb>,
        ud: *mut c_void,
    ) -> *mut Operation;
    pub fn pa_context_set_source_port_by_name(
        c: *mut Context,
        name: *const c_char,
        port: *const c_char,
        cb: Option<SuccessCb>,
        ud: *mut c_void,
    ) -> *mut Operation;
    pub fn pa_context_set_default_source(
        c: *mut Context,
        name: *const c_char,
        cb: Option<SuccessCb>,
        ud: *mut c_void,
    ) -> *mut Operation;
    pub fn pa_context_set_sink_volume_by_name(
        c: *mut Context,
        name: *const c_char,
        volume: *const Cvolume,
        cb: Option<SuccessCb>,
        ud: *mut c_void,
    ) -> *mut Operation;
    pub fn pa_context_set_sink_mute_by_name(
        c: *mut Context,
        name: *const c_char,
        mute: c_int,
        cb: Option<SuccessCb>,
        ud: *mut c_void,
    ) -> *mut Operation;
    pub fn pa_context_set_sink_port_by_name(
        c: *mut Context,
        name: *const c_char,
        port: *const c_char,
        cb: Option<SuccessCb>,
        ud: *mut c_void,
    ) -> *mut Operation;
    pub fn pa_context_set_default_sink(
        c: *mut Context,
        name: *const c_char,
        cb: Option<SuccessCb>,
        ud: *mut c_void,
    ) -> *mut Operation;
    pub fn pa_operation_unref(o: *mut Operation);
    pub fn pa_cvolume_max(v: *const Cvolume) -> u32;
    pub fn pa_cvolume_scale(v: *mut Cvolume, max: u32) -> *mut Cvolume;
    pub fn pa_strerror(error: c_int) -> *const c_char;
    pub fn pa_context_errno(c: *const Context) -> c_int;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{offset_of, size_of};

    /// The layout x86-64's ABI gives the C structs (pulse/*.h): the offsets
    /// of the fields read, worked out by hand from their declarations.
    #[test]
    fn mirrors_the_c_layout() {
        assert_eq!(size_of::<Cvolume>(), 4 + 32 * 4);
        assert_eq!(size_of::<SampleSpec>(), 12);
        assert_eq!(size_of::<ChannelMap>(), 4 + 32 * 4);
        // name 0, index 8, description 16, sample_spec 24 (12),
        // channel_map 36 (132), owner_module 168, volume 172 (132),
        // mute 304, monitor_source 308, monitor_source_name 312, latency
        // 320, driver 328, flags 336, proplist 344, configured_latency 352,
        // base_volume 360, state 364, n_volume_steps 368, card 372, n_ports
        // 376, ports 384, active_port 392.
        assert_eq!(offset_of!(SinkInfo, index), 8);
        assert_eq!(offset_of!(SinkInfo, volume), 172);
        assert_eq!(offset_of!(SinkInfo, mute), 304);
        assert_eq!(offset_of!(SinkInfo, n_ports), 376);
        assert_eq!(offset_of!(SinkInfo, ports), 384);
        assert_eq!(offset_of!(SinkInfo, active_port), 392);
        assert_eq!(offset_of!(SinkInfo, monitor), 308);
        // four pointers, sample_spec 32 (12), default_sink_name 48,
        // default_source_name 56.
        assert_eq!(offset_of!(ServerInfo, default_sink_name), 48);
        assert_eq!(offset_of!(ServerInfo, default_source_name), 56);
        assert_eq!(offset_of!(SinkPortInfo, available), 20);
    }
}
