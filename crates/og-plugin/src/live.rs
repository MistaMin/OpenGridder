//! A bounded audio handoff to a control/network thread. Packet storage is
//! allocated before activation. The realtime callback only moves ownership of
//! those packets, copies samples, and touches atomics; sockets and UI mutexes
//! belong to the worker. Missing/stale packets retain the existing dry fallback.
use crate::{
    session::{AudioLink, CatalogItem, LoadedSlot, ScreenFrame},
    spsc::{self, Consumer, Producer},
    lanes::Lane, AudioGridder, QueuedMidi, RemoteSession,
};
use og_protocol::{HandshakeRequest, PositionInfo};
use openplugin::prelude::{ChannelsMut, Plugin, PluginInfo};
use std::{
    collections::VecDeque,
    net::{Shutdown, TcpStream},
    sync::{
        atomic::{AtomicBool, AtomicI32, AtomicPtr, AtomicU32, AtomicU64, AtomicUsize, Ordering},
        mpsc::{self, SyncSender},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
const POOL: usize = 8;
/// Automation changes one block can carry; the rest ride the next one.
const WRITES: usize = 256;
const FRAMES: usize = 8192;
/// No host write is waiting (the bits of a NaN, which a slot value never is).
const NO_WRITE: u32 = u32::MAX;

struct Packet {
    audio: Vec<Vec<f32>>,
    frames: usize,
    channels: usize,
    start: u64,
    epoch: u64,
    valid: bool,
    /// An offline render: wait for this block however long it takes (within `LATE_LIMIT`).
    offline: bool,
    midi: [QueuedMidi; 256],
    midi_count: usize,
    writes: [(u16, f32); WRITES],
    write_count: usize,
    position: PositionInfo,
}
impl Packet {
    fn new() -> Self {
        Self {
            audio: vec![vec![0.; FRAMES]; 2],
            frames: 0,
            channels: 0,
            start: 0,
            epoch: 0,
            valid: false,
            offline: false,
            midi: [QueuedMidi {
                sample_offset: 0,
                data: [0; 3],
            }; 256],
            midi_count: 0,
            writes: [(0, 0.0); WRITES],
            write_count: 0,
            position: PositionInfo::default(),
        }
    }
}
#[derive(Default)]
pub struct LiveInfo {
    pub connected: bool,
    pub endpoint: String,
    pub catalog: Vec<CatalogItem>,
    pub slots: Vec<LoadedSlot>,
    /// The chain a DAW save should hold, `None` before there is anything to say. It keeps
    /// plug-ins the server refused, and survives a disconnect.
    pub chain: Option<Vec<LoadedSlot>>,
    /// Restores queued but not yet taken by the network worker; until then `chain` is theirs.
    restoring: usize,
    pub error: Option<String>,
    pub cpu: Option<f32>,
    pub screen: Option<ScreenFrame>,
}
/// The automation slots of the connected chain.
#[derive(Default)]
struct Lanes {
    table: Vec<Option<Lane>>,
    /// The value last seen on the server or sent to it, per slot.
    values: Vec<f32>,
    /// Server values the DAW has not been told yet, oldest first.
    feedback: VecDeque<(u16, f32)>,
}
impl Lanes {
    fn target(&self, lane: usize) -> Option<&Lane> {
        self.table.get(lane).and_then(Option::as_ref)
    }
    /// A value read from the server: queue it for the DAW if it moved. A moved value is
    /// newer than a host write still waiting for that slot, which is dropped.
    fn report(&mut self, lane: usize, value: f32, host_writes: &[AtomicU32]) {
        if let Some(stored) = self.values.get_mut(lane) {
            if (*stored - value).abs() > 1.0e-6 || stored.is_nan() {
                *stored = value;
                if let Some(write) = host_writes.get(lane) {
                    write.store(NO_WRITE, Ordering::Release);
                }
                self.feedback.retain(|item| usize::from(item.0) != lane);
                self.feedback.push_back((lane as u16, value));
            }
        }
    }
    /// Take the chain's slots after it changed or was read again. `true` when names changed.
    fn update(&mut self, loaded: &[LoadedSlot], host_writes: &[AtomicU32]) -> bool {
        let table = crate::lanes::table(loaded);
        let renamed = table != self.table;
        if renamed {
            // NaN: every slot of a new table reports its value.
            self.values = vec![f32::NAN; table.len()];
            self.feedback.clear();
            self.table = table;
        }
        for lane in 0..self.table.len() {
            let current = self.table[lane].as_ref().and_then(|target| {
                let slot = loaded.get(target.slot as usize)?;
                slot.params.iter().find(|param| param.idx == target.param).map(|param| param.current)
            });
            if let Some(current) = current {
                self.report(lane, current, host_writes);
            }
        }
        renamed
    }
}
struct Shared {
    stop: AtomicBool,
    connected: AtomicBool,
    ready: AtomicBool,
    epoch: AtomicU64,
    latency: AtomicUsize,
    selection: AtomicI32,
    info: Mutex<LiveInfo>,
    lanes: Mutex<Lanes>,
    /// Per slot, the host's value the server has not confirmed yet, as `f32` bits. Audio
    /// blocks deliver these; a save sends the rest.
    host_writes: Box<[AtomicU32]>,
    /// Advances when slot names change.
    lane_revision: AtomicU64,
    /// Keep a parameter table with the slot names (for the SDK entries).
    naming: AtomicBool,
    named_info: AtomicPtr<PluginInfo>,
    sockets: Mutex<Vec<TcpStream>>,
    /// Editor frames from the screen socket, oldest first. They are PNG deltas over the
    /// previous frame (AudioGridder's diff detection), so they are applied in order.
    screen: Mutex<VecDeque<ScreenFrame>>,
    /// A remote editor is open: set on edit, cleared on hide, a server-side close, or disconnect.
    editor_open: AtomicBool,
    /// The session should have remote plug-ins, so an offline render without them is wrong.
    wants_chain: AtomicBool,
    /// The connected session's audio socket, used only by the audio thread, tagged with a
    /// generation so a late failure of an old link cannot drop a newer session.
    audio_link: Mutex<Option<(u64, AudioLink)>>,
    audio_generation: AtomicU64,
    /// Generation of a link the audio thread lost (0: none); the network thread reconnects.
    audio_lost: AtomicU64,
    /// Block period for the audio thread's real-time policy (f64 bits, ms).
    audio_period: AtomicU64,
}
/// Frames kept for the UI. When it falls behind, the oldest go; a full frame follows
/// within a second (every 20th capture), so the picture recovers.
const SCREEN_QUEUE: usize = 64;
pub enum LiveCommand {
    Connect {
        endpoint: String,
        request: HandshakeRequest,
        saved: Vec<LoadedSlot>,
    },
    Disconnect,
    /// Chain restored from the DAW state; it is (re)built on the next connect.
    Restore(Vec<LoadedSlot>),
    Add {
        id: String,
        settings: String,
    },
    Delete(i32),
    Bypass(i32, bool),
    Move(i32, bool),
    Parameter(i32, i32, f32),
    Edit(i32),
    /// Edit with the window's top-left in top-left-origin screen coordinates.
    EditAt(i32, i32, i32),
    Hide,
    Mouse {
        kind: u8,
        x: f32,
        y: f32,
        shift: bool,
        ctrl: bool,
        alt: bool,
        dx: f32,
        dy: f32,
    },
    Key(Vec<u16>),
    /// Fetch the plugin list again (the plugin browser is opening).
    RefreshCatalog,
    /// Read every slot's settings (with the plugin's state) now; reply when done.
    SyncSettings(SyncSender<()>),
    Oversampling(i32, i32),
    Preset(i32, i32),
    /// Apply saved settings (plugin state and values) to a running slot (A/B switch).
    ApplySettings(i32, String),
}
struct Owner {
    shared: Arc<Shared>,
    sender: SyncSender<LiveCommand>,
    thread: Mutex<Option<JoinHandle<()>>>,
}
impl Drop for Owner {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        if let Ok(sockets) = self.shared.sockets.lock() {
            for s in sockets.iter() {
                let _ = s.shutdown(Shutdown::Both);
            }
        }
        if let Ok(mut handle) = self.thread.lock() {
            if let Some(t) = handle.take() {
                let _ = t.join();
            }
        }
    }
}
#[derive(Clone)]
pub struct LiveController(Arc<Owner>);
impl LiveController {
    /// Advances whenever an automation slot gets another parameter.
    pub fn lane_revision(&self) -> u64 {
        self.0.shared.lane_revision.load(Ordering::Acquire)
    }
    /// "Plug-in: Parameter" for an automation slot in use.
    pub fn lane_name(&self, lane: usize) -> Option<String> {
        let lanes = self.0.shared.lanes.lock().unwrap_or_else(|p| p.into_inner());
        lanes.target(lane).map(|target| target.name.clone())
    }
    /// Build `named_info` whenever the slot names change.
    pub(crate) fn name_parameters(&self) {
        self.0.shared.naming.store(true, Ordering::Release);
    }
    /// The parameter table with the current slot names, once there is one. Realtime safe.
    pub(crate) fn named_info(&self) -> Option<&'static PluginInfo> {
        // SAFETY: only leaked `'static` tables are ever stored.
        unsafe { self.0.shared.named_info.load(Ordering::Acquire).as_ref() }
    }
    /// The host changed an automation slot. Realtime safe.
    pub fn host_write(&self, lane: usize, value: f32) {
        if let Some(write) = self.0.shared.host_writes.get(lane) {
            write.store(value.to_bits(), Ordering::Release);
        }
    }
    /// `take_slot_value` that gives up instead of waiting, for the audio thread.
    pub(crate) fn try_take_slot_value(&self) -> Option<(u16, f32)> {
        self.0.shared.lanes.try_lock().ok()?.feedback.pop_front()
    }
    /// The oldest slot value the server changed (the remote editor, a preset, a restore),
    /// for the format shell to show and record in the DAW.
    pub fn take_slot_value(&self) -> Option<(u16, f32)> {
        self.0.shared.lanes.lock().unwrap_or_else(|p| p.into_inner()).feedback.pop_front()
    }
    /// Bounded control queue; the UI can report backpressure instead of blocking.
    pub fn send(&self, command: LiveCommand) -> bool {
        self.0.sender.try_send(command).is_ok()
    }
    pub fn connect(&self, endpoint: &str, request: HandshakeRequest) -> bool {
        self.send(LiveCommand::Connect {
            endpoint: endpoint.to_owned(),
            request,
            saved: Vec::new(),
        })
    }
    /// Rebuild `saved` on the server, now if connected (by reconnecting) or once a server answers.
    pub fn restore(&self, saved: Vec<LoadedSlot>) -> bool {
        // Recorded now, so a save right after a load writes the loaded chain.
        let mut info = self.0.shared.info.lock().unwrap_or_else(|p| p.into_inner());
        let previous = info.chain.replace(saved.clone());
        self.0.shared.wants_chain.store(!saved.is_empty(), Ordering::Release);
        info.restoring += 1;
        let sent = self.send(LiveCommand::Restore(saved));
        if !sent {
            info.restoring -= 1;
            info.chain = previous;
        }
        sent
    }
    pub fn with_info<R>(&self, f: impl FnOnce(&LiveInfo) -> R) -> R {
        let info = self.0.shared.info.lock().unwrap_or_else(|p| p.into_inner());
        f(&info)
    }
    pub fn latency(&self) -> usize {
        self.0.shared.latency.load(Ordering::Acquire)
    }
    pub fn connected(&self) -> bool {
        self.0.shared.connected.load(Ordering::Acquire)
    }
    /// Read every slot's settings from the server now (the DAW is saving). Waits up to
    /// `timeout`; on timeout the last periodic read is saved (AudioGridder blocks the same way).
    pub fn sync_settings(&self, timeout: Duration) -> bool {
        if !self.connected() {
            return false;
        }
        let (done, wait) = mpsc::sync_channel(1);
        if !self.send(LiveCommand::SyncSettings(done)) {
            return false;
        }
        wait.recv_timeout(timeout).is_ok()
    }

    /// The oldest editor frame not yet shown.
    pub fn pop_screen(&self) -> Option<ScreenFrame> {
        self.0.shared.screen.lock().unwrap_or_else(|p| p.into_inner()).pop_front()
    }
    pub fn editor_open(&self) -> bool {
        self.0.shared.editor_open.load(Ordering::Acquire)
    }
    /// Mark the editor open (or closed) now, before the queued command reaches the worker.
    pub fn set_editor_open(&self, open: bool) {
        self.0.shared.editor_open.store(open, Ordering::Release);
    }
}
pub struct LiveAudio {
    shared: Arc<Shared>,
    requests: Producer<Box<Packet>>,
    returns: Consumer<Box<Packet>>,
    #[allow(clippy::vec_box)] // packets move through the queues by pointer, never by copy
    free: Vec<Box<Packet>>,
    epoch: u64,
}
impl LiveAudio {
    pub fn new() -> (Self, LiveController) {
        let (requests, receive) = spsc::channel(POOL);
        let (return_tx, returns) = spsc::channel(POOL);
        let (sender, commands) = mpsc::sync_channel(32);
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            connected: AtomicBool::new(false),
            ready: AtomicBool::new(false),
            epoch: AtomicU64::new(1),
            latency: AtomicUsize::new(0),
            selection: AtomicI32::new(0),
            info: Mutex::new(LiveInfo::default()),
            lanes: Mutex::new(Lanes::default()),
            host_writes: (0..crate::AUTOMATION_SLOTS).map(|_| AtomicU32::new(NO_WRITE)).collect(),
            lane_revision: AtomicU64::new(0),
            naming: AtomicBool::new(false),
            named_info: AtomicPtr::new(std::ptr::null_mut()),
            sockets: Mutex::new(Vec::new()),
            screen: Mutex::new(VecDeque::new()),
            editor_open: AtomicBool::new(false),
            wants_chain: AtomicBool::new(false),
            audio_link: Mutex::new(None),
            audio_generation: AtomicU64::new(0),
            audio_lost: AtomicU64::new(0),
            audio_period: AtomicU64::new(10.0f64.to_bits()),
        });
        let worker_shared = shared.clone();
        let handle = thread::Builder::new()
            .name("ag-network".into())
            .spawn(move || run(worker_shared, commands))
            .expect("network worker");
        // Audio has its own (real-time) thread, as AudioGridder's AudioStreamer: a slow
        // command (loading a big plugin can take seconds) never holds up the audio.
        let audio_shared = shared.clone();
        thread::Builder::new()
            .name("ag-audio".into())
            .spawn(move || audio_thread(audio_shared, receive, return_tx))
            .expect("audio worker");
        let control = LiveController(Arc::new(Owner {
            shared: shared.clone(),
            sender,
            thread: Mutex::new(Some(handle)),
        }));
        (
            Self {
                shared,
                requests,
                returns,
                free: (0..POOL).map(|_| Box::new(Packet::new())).collect(),
                epoch: 0,
            },
            control,
        )
    }
    fn receive(&mut self, plugin: &mut AudioGridder, wanted: Option<u64>) -> bool {
        let mut found = false;
        while let Some(packet) = self.returns.pop() {
            if packet.valid && packet.epoch == self.epoch {
                plugin.push_tagged_wet_frames(
                    packet.start,
                    &packet.audio[..packet.channels],
                    packet.frames,
                );
                found |= wanted == Some(packet.start);
            }
            self.free.push(packet);
        }
        found
    }
    fn before(&mut self, plugin: &mut AudioGridder) {
        let epoch = self.shared.epoch.load(Ordering::Acquire);
        if epoch != self.epoch {
            self.epoch = epoch;
            plugin.clear_wet_ring();
        }
        plugin.note_chain_ready(self.shared.ready.load(Ordering::Acquire));
        plugin.note_remote_latency(self.shared.latency.load(Ordering::Acquire));
        self.receive(plugin, None);
    }
    fn after(&mut self, plugin: &mut AudioGridder, start: u64, position: PositionInfo, offline: bool) -> Option<u64> {
        self.shared
            .selection
            .store(plugin.values[1].round() as i32, Ordering::Release);
        if !self.shared.connected.load(Ordering::Acquire) || plugin.outbound_frames == 0 {
            return None;
        }
        let mut packet = self.free.pop()?;
        packet.frames = plugin.outbound_frames.min(FRAMES);
        packet.channels = plugin.outbound_channels.min(2);
        packet.start = start;
        packet.position = position;
        packet.epoch = self.epoch;
        packet.valid = false;
        packet.offline = offline;
        for ch in 0..packet.channels {
            packet.audio[ch][..packet.frames]
                .copy_from_slice(&plugin.outbound[ch][..packet.frames]);
        }
        let midi = plugin.block_midi();
        packet.midi_count = midi.len().min(256);
        packet.midi[..packet.midi_count].copy_from_slice(&midi[..packet.midi_count]);
        packet.write_count = plugin.drain_slot_writes(&mut packet.writes);
        match self.requests.push(packet) {
            Ok(()) => Some(start),
            Err(packet) => {
                self.free.push(packet);
                None
            }
        }
    }
    pub fn process(
        &mut self,
        plugin: &mut AudioGridder,
        io: &mut [Vec<f32>],
        frames: usize,
        position: PositionInfo,
        offline: bool,
    ) -> bool {
        self.before(plugin);
        let start = plugin.clock;
        plugin.set_offline(false);
        // Waiting belongs to this tagged transport, not the older untagged offline mailbox.
        plugin.process(&mut ChannelsMut::new(io), frames);
        let sent = self.after(plugin, start, position, offline);
        self.offline_wait(plugin, sent, offline)
    }
    pub fn process_f64(
        &mut self,
        plugin: &mut AudioGridder,
        io: &mut [Vec<f64>],
        frames: usize,
        position: PositionInfo,
        offline: bool,
    ) -> bool {
        self.before(plugin);
        let start = plugin.clock;
        plugin.set_offline(false);
        plugin.process_f64(io, frames);
        let sent = self.after(plugin, start, position, offline);
        self.offline_wait(plugin, sent, offline)
    }
    /// Offline, wait for this block. `false`: it never came and the render holds
    /// unprocessed audio, which the format shell reports to the host as a failed block.
    fn offline_wait(&mut self, plugin: &mut AudioGridder, sent: Option<u64>, offline: bool) -> bool {
        if !offline || plugin.values[0] >= 0.5 {
            return true;
        }
        let wanted = self.shared.wants_chain.load(Ordering::Acquire);
        if sent.is_none() {
            return !wanted || plugin.outbound_frames == 0;
        }
        // The audio thread gives up first (`LATE_LIMIT` per outstanding reply).
        let deadline = Instant::now() + OFFLINE_LIMIT;
        loop {
            if self.receive(plugin, sent) {
                return true;
            }
            let failed = !self.shared.connected.load(Ordering::Acquire) || self.free.len() == POOL;
            if failed || Instant::now() >= deadline {
                return !wanted;
            }
            thread::sleep(Duration::from_micros(200));
        }
    }
}
const OFFLINE_LIMIT: Duration = Duration::from_secs(11);
const RETRY_INTERVAL: Duration = Duration::from_secs(2);
/// How often loaded plugins' settings are re-read for state saves and reconnect replays.
// The plugin's full state comes with the settings (it can be large): every 10 s, plus a
// fresh read whenever the DAW saves (`LiveController::sync_settings`).
const SETTINGS_INTERVAL: Duration = Duration::from_secs(10);
struct Target {
    endpoint: String,
    request: HandshakeRequest,
    saved: Vec<LoadedSlot>,
}
/// Keep the chain of a session that just died so the reconnect restores the same plugins.
fn remember_chain(target: &mut Option<Target>, session: &RemoteSession) {
    if let Some(t) = target.as_mut() {
        t.saved = session.chain();
    }
}
/// Socket errors that mean the server went away (restart, rescan, crash), not a refused command.
/// The command channel can no longer be trusted (connection gone, timeout, garbled or late
/// reply). Only a server refusal leaves it in step.
fn breaks_session(e: &std::io::Error) -> bool {
    is_connection_lost(e) || !crate::session::is_refusal(e)
}

fn is_connection_lost(e: &std::io::Error) -> bool {
    use std::io::ErrorKind::*;
    matches!(e.kind(), BrokenPipe | ConnectionReset | ConnectionAborted | NotConnected | UnexpectedEof)
}
fn snapshot(shared: &Shared, session: &mut RemoteSession) {
    let missing = session.assign_lanes();
    if missing > 0 {
        shared.info.lock().unwrap_or_else(|p| p.into_inner()).error =
            Some(format!("No automation slot left for {missing} parameters"));
    }
    shared
        .latency
        .store(session.latency_samples().max(0) as usize, Ordering::Release);
    shared
        .ready
        .store(!session.loaded().is_empty(), Ordering::Release);
    let mut info = shared.info.lock().unwrap_or_else(|p| p.into_inner());
    info.connected = true;
    // The error is cleared where things recover (connect, a successful add), not here:
    // this runs after a refused command too, and would hide its message.
    info.slots = session.loaded().to_vec();
    let renamed = {
        let mut lanes = shared.lanes.lock().unwrap_or_else(|p| p.into_inner());
        lanes.update(session.loaded(), &shared.host_writes).then(|| lanes.table.clone())
    };
    if let Some(table) = renamed {
        if shared.naming.load(Ordering::Acquire) {
            let info = crate::named_info(&table);
            shared.named_info.store(std::ptr::from_ref(info).cast_mut(), Ordering::Release);
        }
        shared.lane_revision.fetch_add(1, Ordering::AcqRel);
    }
    if info.restoring == 0 {
        let chain = session.chain();
        shared.wants_chain.store(!chain.is_empty(), Ordering::Release);
        info.chain = Some(chain);
    }
}
/// Drain command-in pushes and screen frames on their own threads (blocking reads), so a
/// busy UI or worker never leaves the server's writes stuck. Both end when the sockets
/// are shut down at disconnect.
fn spawn_readers(shared: &Arc<Shared>, mut inbound: TcpStream, mut screen: TcpStream) {
    let screen_shared = Arc::clone(shared);
    let _ = thread::Builder::new().name("ag-screen".into()).spawn(move || loop {
        match crate::session::read_pending(&mut screen) {
            Ok(Some((og_protocol::command::SCREEN_CAPTURE, body))) => {
                if let Some(frame) = crate::session::screen_frame(&body) {
                    let mut queue = screen_shared.screen.lock().unwrap_or_else(|p| p.into_inner());
                    if queue.len() >= SCREEN_QUEUE {
                        queue.pop_front();
                    }
                    queue.push_back(frame);
                }
            }
            Ok(_) => {}
            Err(_) => break,
        }
    });
    let inbound_shared = Arc::clone(shared);
    let _ = thread::Builder::new().name("ag-command-in".into()).spawn(move || loop {
        match crate::session::read_pending(&mut inbound) {
            // The editor was closed on the server (`Worker::sendHideEditor`).
            Ok(Some((og_protocol::command::HIDE_PLUGIN, _))) => {
                inbound_shared.editor_open.store(false, Ordering::Release);
            }
            // A parameter moved in the remote editor.
            Ok(Some((og_protocol::command::PARAMETER_VALUE, body))) => {
                if let Some((slot, param, value, _)) = og_protocol::command::read_parameter_value(&body) {
                    let mut lanes = inbound_shared.lanes.lock().unwrap_or_else(|p| p.into_inner());
                    let lane = lanes.table.iter().position(|t| t.as_ref().is_some_and(|t| t.slot == slot && t.param == param));
                    if let Some(lane) = lane {
                        lanes.report(lane, value, &inbound_shared.host_writes);
                    }
                }
            }
            Ok(_) => {}
            Err(_) => break,
        }
    });
}

fn disconnect(shared: &Shared, error: Option<String>) {
    shared.connected.store(false, Ordering::Release);
    shared.ready.store(false, Ordering::Release);
    shared.latency.store(0, Ordering::Release);
    shared.epoch.fetch_add(1, Ordering::AcqRel);
    // Shut the sockets down (not just drop these clones) so the reader threads' clones
    // stop blocking and the server sees the session end.
    for socket in shared.sockets.lock().unwrap_or_else(|p| p.into_inner()).drain(..) {
        let _ = socket.shutdown(Shutdown::Both);
    }
    *shared.audio_link.lock().unwrap_or_else(|p| p.into_inner()) = None;
    shared.screen.lock().unwrap_or_else(|p| p.into_inner()).clear();
    shared.editor_open.store(false, Ordering::Release);
    let mut info = shared.info.lock().unwrap_or_else(|p| p.into_inner());
    info.connected = false;
    info.error = error;
    info.screen = None;
}
/// Send the host's slot changes no audio block has delivered, so the settings read next
/// hold them (a DAW may save without processing).
fn send_host_writes(shared: &Shared, session: &mut RemoteSession) -> std::io::Result<()> {
    for (lane, write) in shared.host_writes.iter().enumerate() {
        let bits = write.swap(NO_WRITE, Ordering::AcqRel);
        if bits == NO_WRITE {
            continue;
        }
        let value = f32::from_bits(bits);
        let target = {
            let mut lanes = shared.lanes.lock().unwrap_or_else(|p| p.into_inner());
            let target = lanes.target(lane).map(|t| (t.slot, t.param));
            if let (Some(_), Some(stored)) = (target, lanes.values.get_mut(lane)) {
                *stored = value;
            }
            target
        };
        if let Some((slot, param)) = target {
            session.set_parameter(slot, param, value)?;
        }
    }
    Ok(())
}
fn run(shared: Arc<Shared>, commands: mpsc::Receiver<LiveCommand>) {
    let mut session: Option<RemoteSession> = None;
    let mut selected = 0;
    let mut last_cpu = Instant::now();
    // The server this insert should be connected to. While there is no session the worker
    // retries it, so an insert created before the server is up (or one whose server restarted,
    // e.g. for a rescan) connects on its own. `saved` is the chain to restore on reconnect.
    let mut target: Option<Target> = None;
    let mut next_retry = Instant::now();
    let mut last_settings = Instant::now();
    while !shared.stop.load(Ordering::Acquire) {
        while let Ok(command) = commands.try_recv() {
            if let LiveCommand::Connect {
                endpoint,
                request,
                saved,
            } = command
            {
                // Switching or re-announcing the server keeps the chain: the live one if there
                // is a session, otherwise the one waiting to be restored.
                let saved = if !saved.is_empty() {
                    saved
                } else if let Some(s) = session.as_ref() {
                    s.chain()
                } else {
                    target.take().map(|t| t.saved).unwrap_or_default()
                };
                disconnect(&shared, None);
                session = None;
                target = Some(Target { endpoint, request, saved });
                next_retry = Instant::now();
                continue;
            }
            if let LiveCommand::Restore(saved) = command {
                {
                    let mut info = shared.info.lock().unwrap_or_else(|p| p.into_inner());
                    info.restoring = info.restoring.saturating_sub(1);
                }
                match target.as_mut() {
                    Some(t) => t.saved = saved,
                    None => {
                        target = Some(Target {
                            endpoint: format!("127.0.0.1:{}", og_protocol::SERVER_PORT),
                            request: HandshakeRequest::default(),
                            saved,
                        })
                    }
                }
                if session.take().is_some() {
                    disconnect(&shared, None);
                }
                next_retry = Instant::now();
                continue;
            }
            if matches!(command, LiveCommand::Disconnect) {
                session = None;
                target = None;
                disconnect(&shared, None);
                continue;
            }
            let Some(s) = session.as_mut() else {
                continue;
            };
            let result = match command {
                LiveCommand::Add { id, settings } => s.add_plugin(&id, &settings).map(|()| {
                    shared.info.lock().unwrap_or_else(|p| p.into_inner()).error = None;
                }),
                LiveCommand::Delete(i) => s.unload_plugin(i),
                LiveCommand::Bypass(i, true) => s.bypass_plugin(i),
                LiveCommand::Bypass(i, false) => s.unbypass_plugin(i),
                LiveCommand::Move(i, true) => s.move_up(i),
                LiveCommand::Move(i, false) => s.move_down(i),
                LiveCommand::Parameter(i, p, v) => s.set_parameter(i, p, v),
                LiveCommand::Edit(i) => {
                    shared.screen.lock().unwrap_or_else(|p| p.into_inner()).clear();
                    shared.editor_open.store(true, Ordering::Release);
                    s.edit_plugin(i)
                }
                LiveCommand::EditAt(i, x, y) => {
                    shared.screen.lock().unwrap_or_else(|p| p.into_inner()).clear();
                    shared.editor_open.store(true, Ordering::Release);
                    s.edit_plugin_at(i, x, y)
                }
                LiveCommand::Hide => {
                    shared.editor_open.store(false, Ordering::Release);
                    s.hide_plugin()
                }
                LiveCommand::Mouse { kind, x, y, shift, ctrl, alt, dx, dy } => {
                    s.send_mouse_event(kind, x, y, shift, ctrl, alt, dx, dy)
                }
                LiveCommand::Key(codes) => s.send_key(&codes),
                LiveCommand::SyncSettings(done) => {
                    let result = send_host_writes(&shared, s).and_then(|()| s.refresh_settings());
                    if result.is_ok() {
                        snapshot(&shared, s); // the saving thread reads these slots next
                    }
                    let _ = done.try_send(());
                    result
                }
                LiveCommand::RefreshCatalog => s.refresh_catalog().map(|()| {
                    shared.info.lock().unwrap_or_else(|p| p.into_inner()).catalog = s.catalog_items().to_vec();
                }),
                LiveCommand::Oversampling(i, n) => s.set_oversampling(i, n),
                LiveCommand::Preset(i, p) => s.set_preset(i, p, 0),
                LiveCommand::ApplySettings(i, settings) => s.apply_settings(i, &settings),
                _ => Ok(()),
            };
            match result {
                // A timeout or a garbled reply leaves a reply in flight: every later command
                // would read the previous one's answer. Reconnect (the chain is restored).
                Err(e) if breaks_session(&e) => {
                    remember_chain(&mut target, s);
                    disconnect(&shared, Some(e.to_string()));
                    session = None;
                    next_retry = Instant::now() + RETRY_INTERVAL;
                }
                Err(e) => {
                    shared.info.lock().unwrap_or_else(|p| p.into_inner()).error = Some(e.to_string());
                    snapshot(&shared, s);
                }
                Ok(()) => snapshot(&shared, s),
            }
        }
        if session.is_none() && Instant::now() >= next_retry {
            if let Some(t) = target.as_ref() {
                shared.info.lock().unwrap_or_else(|p| p.into_inner()).endpoint = t.endpoint.clone();
                let (host, port) = crate::parse_server(&t.endpoint);
                match RemoteSession::connect_host(&host, port, t.request.clone()).and_then(|mut s| {
                    let skipped = s.replay(&t.saved)?;
                    Ok((s, skipped))
                }) {
                    Ok((mut s, skipped)) => {
                        shared.info.lock().unwrap_or_else(|p| p.into_inner()).error =
                            (!skipped.is_empty()).then(|| format!("Not on this server: {}", skipped.join(", ")));
                        *shared.sockets.lock().unwrap_or_else(|p| p.into_inner()) =
                            s.shutdown_handles().unwrap_or_default();
                        if let Ok(link) = s.audio_link() {
                            let generation = shared.audio_generation.fetch_add(1, Ordering::AcqRel) + 1;
                            let period = og_protocol::realtime::block_period_ms(t.request.samples_per_block, t.request.sample_rate);
                            shared.audio_period.store(period.to_bits(), Ordering::Release);
                            *shared.audio_link.lock().unwrap_or_else(|p| p.into_inner()) = Some((generation, link));
                        }
                        if let Ok((inbound, screen)) = s.reader_sockets() {
                            spawn_readers(&shared, inbound, screen);
                        }
                        shared
                            .info
                            .lock()
                            .unwrap_or_else(|p| p.into_inner())
                            .catalog = s.catalog_items().to_vec();
                        snapshot(&shared, &mut s);
                        shared.connected.store(true, Ordering::Release);
                        session = Some(s);
                        // A replayed chain already holds the selected plugin; do not add it again.
                        selected = if t.saved.is_empty() { 0 } else { shared.selection.load(Ordering::Acquire) };
                        last_settings = Instant::now();
                    }
                    Err(e) => {
                        disconnect(&shared, Some(e.to_string()));
                        next_retry = Instant::now() + RETRY_INTERVAL;
                    }
                }
            }
        }
        if let Some(s) = session.as_mut() {
            let next = shared.selection.load(Ordering::Acquire);
            if next > 0 && next != selected {
                if let Some(id) = s.catalog_ids().get((next - 1) as usize).cloned() {
                    match s.add_plugin(&id, "") {
                        Ok(()) => snapshot(&shared, s),
                        Err(e) if breaks_session(&e) => {
                            remember_chain(&mut target, s);
                            disconnect(&shared, Some(e.to_string()));
                            session = None;
                            next_retry = Instant::now() + RETRY_INTERVAL;
                            selected = next;
                            continue;
                        }
                        Err(e) => {
                            shared.info.lock().unwrap_or_else(|p| p.into_inner()).error =
                                Some(e.to_string())
                        }
                    }
                }
                selected = next;
            }
            if last_cpu.elapsed() > Duration::from_secs(1) {
                last_cpu = Instant::now();
                match s.cpu_load() {
                    Ok(cpu) => shared.info.lock().unwrap_or_else(|p| p.into_inner()).cpu = Some(cpu),
                    Err(e) if breaks_session(&e) => {
                        remember_chain(&mut target, s);
                        disconnect(&shared, Some(e.to_string()));
                        session = None;
                        next_retry = Instant::now() + RETRY_INTERVAL;
                        continue;
                    }
                    Err(_) => {}
                }
            }
            if !s.loaded().is_empty() && last_settings.elapsed() > SETTINGS_INTERVAL {
                last_settings = Instant::now();
                match s.refresh_settings() {
                    Ok(()) => snapshot(&shared, s),
                    Err(e) if breaks_session(&e) => {
                        remember_chain(&mut target, s);
                        disconnect(&shared, Some(e.to_string()));
                        session = None;
                        next_retry = Instant::now() + RETRY_INTERVAL;
                    }
                    Err(_) => {}
                }
            }
        }
        // The audio thread lost this session's audio socket: reconnect.
        let lost = shared.audio_lost.swap(0, Ordering::AcqRel);
        if lost != 0 && lost == shared.audio_generation.load(Ordering::Acquire) {
            if let Some(s) = session.as_ref() {
                remember_chain(&mut target, s);
                disconnect(&shared, Some("audio connection lost".into()));
                session = None;
                next_retry = Instant::now() + RETRY_INTERVAL;
            }
        }
        thread::sleep(Duration::from_millis(2));
    }
}

/// Exchanges the host's audio blocks with the server, on a real-time thread with the block
/// period (AudioGridder's AudioStreamer, `startRealtimeThread`).
fn audio_thread(shared: Arc<Shared>, mut requests: Consumer<Box<Packet>>, mut returns: Producer<Box<Packet>>) {
    let mut applied_period = 0.0f64;
    while !shared.stop.load(Ordering::Acquire) {
        let Some(mut packet) = requests.pop() else {
            thread::sleep(Duration::from_micros(500));
            continue;
        };
        let period = f64::from_bits(shared.audio_period.load(Ordering::Acquire));
        if period != applied_period {
            og_protocol::realtime::make_current_thread_realtime(period);
            applied_period = period;
        }
        if packet.epoch == shared.epoch.load(Ordering::Acquire) {
            let mut link = shared.audio_link.lock().unwrap_or_else(|p| p.into_inner());
            if let Some((generation, audio)) = link.as_mut() {
                let input: Vec<Vec<f32>> = packet.audio[..packet.channels].iter().map(|ch| ch[..packet.frames].to_vec()).collect();
                let midi = &packet.midi[..packet.midi_count];
                let mut sent: Vec<(usize, u32)> = Vec::new();
                let writes: Vec<(i32, i32, f32)> = {
                    let mut lanes = shared.lanes.lock().unwrap_or_else(|p| p.into_inner());
                    packet.writes[..packet.write_count]
                        .iter()
                        .filter_map(|&(lane, value)| {
                            let target = lanes.target(usize::from(lane))?;
                            let write = (target.slot, target.param, value);
                            sent.push((usize::from(lane), value.to_bits()));
                            if let Some(stored) = lanes.values.get_mut(usize::from(lane)) {
                                *stored = value;
                            }
                            Some(write)
                        })
                        .collect()
                };
                let reply = if packet.offline {
                    exchange_offline(audio, &input, midi, &writes, packet.position, &shared.stop)
                } else {
                    audio.exchange(&input, midi, &writes, packet.position)
                };
                match reply {
                    Ok(Some(output)) => {
                        for (ch, src) in output.iter().take(packet.channels).enumerate() {
                            packet.audio[ch][..packet.frames].copy_from_slice(&src[..packet.frames]);
                        }
                        packet.valid = true;
                        // The server has these now; a newer value stays waiting.
                        for &(lane, bits) in &sent {
                            if let Some(write) = shared.host_writes.get(lane) {
                                let _ = write.compare_exchange(bits, NO_WRITE, Ordering::AcqRel, Ordering::Relaxed);
                            }
                        }
                        shared.latency.store(audio.latency_samples().max(0) as usize, Ordering::Release);
                    }
                    // The server is late (overloaded): this block stays dry, the link stays.
                    Ok(None) => {}
                    Err(_) => {
                        shared.audio_lost.store(*generation, Ordering::Release);
                        *link = None;
                    }
                }
            }
        }
        while let Err(back) = returns.push(packet) {
            packet = back;
            if shared.stop.load(Ordering::Acquire) {
                return;
            }
            thread::sleep(Duration::from_millis(1));
        }
    }
}

/// One block of an offline render: first drain a reply left over from real-time playback,
/// then send this block and wait for its own answer.
fn exchange_offline(
    audio: &mut AudioLink,
    input: &[Vec<f32>],
    midi: &[QueuedMidi],
    writes: &[(i32, i32, f32)],
    position: PositionInfo,
    stop: &AtomicBool,
) -> std::io::Result<Option<Vec<Vec<f32>>>> {
    while audio.is_late() && !stop.load(Ordering::Acquire) {
        audio.finish()?;
    }
    if let Some(output) = audio.exchange(input, midi, writes, position)? {
        return Ok(Some(output));
    }
    while audio.is_late() && !stop.load(Ordering::Acquire) {
        if let Some(output) = audio.finish()? {
            return Ok(Some(output));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn live_worker_streams_gain_offline_without_socket_calls_on_the_callback() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || og_server::serve_worker(listener));
        let (mut live, control) = LiveAudio::new();
        assert!(control.send(LiveCommand::Connect {
            endpoint: format!("127.0.0.1:{port}"),
            request: HandshakeRequest {
                samples_per_block: 64,
                ..HandshakeRequest::default()
            },
            saved: vec![LoadedSlot {
                name: "OpenGridder Host Gain".into(),
                id: crate::BUILTIN_GAIN_ID.into(),
                settings: "6".into(),
                layout: "Stereo".into(),
                mono: 0,
                bypassed: false,
                oversampling: 1,
                lane: None,
                params: Vec::new(),
                presets: Vec::new(),
            }]
        }));
        let limit = Instant::now() + Duration::from_secs(5);
        while !control.connected() && Instant::now() < limit {
            thread::sleep(Duration::from_millis(1));
        }
        assert!(
            control.connected(),
            "{:?}",
            control.with_info(|i| i.error.clone())
        );
        let mut plugin = AudioGridder::new();
        plugin.set_param("latency_profile", 3.);
        plugin.prepare(48000., 64, 2);
        let mut io = vec![vec![1.; 64]; 2];
        for _ in 0..24 {
            io.iter_mut().for_each(|ch| ch.fill(1.));
            live.process(&mut plugin, &mut io, 64, PositionInfo::default(), true);
        }
        let expected = 10f32.powf(6. / 20.);
        for value in io.iter().flatten() {
            assert!(
                (value - expected).abs() < 1e-5,
                "live sample {value}, expected {expected}"
            );
        }
        assert_eq!(plugin.latency(), 1024);
        assert_eq!(control.with_info(|i| i.slots.len()), 1);
        drop(control);
        drop(live);
        assert!(server.join().unwrap().is_ok());
    }
}
