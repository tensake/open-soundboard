//! Linux implementation of audio forwarding using PipeWire.

mod icon;

use crate::audio::PlaybackState;
use crate::audio::helpers::pcm;
use crate::audio::output;
use crate::types::AudioApp;
use pipewire::{
    channel,
    context::ContextRc,
    core::CoreRc,
    keys,
    main_loop::MainLoopRc,
    properties::properties,
    registry::GlobalObject,
    spa::{
        param::{
            ParamType,
            audio::{AudioFormat, AudioInfoRaw},
        },
        pod::{Object, Pod, Property, Value, serialize::PodSerializer},
        utils::{Direction, SpaTypes, dict::DictRef},
    },
    stream::{StreamFlags, StreamRc},
    types::ObjectType,
};
use ringbuf::HeapProd;
use std::{
    any::Any,
    cell::RefCell,
    collections::{HashMap, HashSet},
    error::Error,
    rc::Rc,
    sync::atomic::{AtomicU8, Ordering},
    sync::{Arc, mpsc},
    time::Duration,
};

type StreamMap = Rc<RefCell<HashMap<u32, (StreamRc, Box<dyn Any>)>>>;
type ClientMap = Rc<RefCell<HashMap<u32, (u32, Vec<String>)>>>;
type NodeList = Rc<RefCell<Vec<(u32, String, Vec<String>)>>>;

const HINT_KEYS: &[&str] = &[
    "application.icon-name",
    "application.icon_name",
    "media.icon-name",
    "media.icon_name",
    "pipewire.access.portal.app_id",
    "application.id",
    "application.process.binary",
    "application.name",
    "node.name",
];

fn collect_hints(props: &DictRef) -> Vec<String> {
    HINT_KEYS
        .iter()
        .filter_map(|key| props.get(key))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// Lists all audio applications that are currently playing.
pub fn list_applications() -> Result<Vec<AudioApp>, Box<dyn std::error::Error>> {
    pipewire::init();
    let mainloop = MainLoopRc::new(None)?;
    let context = ContextRc::new(&mainloop, None)?;
    let core = context.connect_rc(None)?;
    let registry = core.get_registry_rc()?;
    let clients: ClientMap = Rc::new(RefCell::new(HashMap::new()));
    let nodes: NodeList = Rc::new(RefCell::new(Vec::new()));
    let own_pid = std::process::id();

    let _registry_listener = registry
        .add_listener_local()
        .global({
            let clients = clients.clone();
            let nodes = nodes.clone();
            move |global: &GlobalObject<_>| {
                let Some(props) = global.props else { return };

                // Get clients for having PIDs
                if global.type_ == ObjectType::Client
                    && let Some(pid) = props
                        .get("pipewire.sec.pid")
                        .and_then(|s| s.parse::<u32>().ok())
                {
                    clients
                        .borrow_mut()
                        .insert(global.id, (pid, collect_hints(props)));
                }

                // Get currently playing audio output nodes
                if global.type_ == ObjectType::Node
                    && props.get("media.class") == Some("Stream/Output/Audio")
                    && let Some(client_id) =
                        props.get("client.id").and_then(|s| s.parse::<u32>().ok())
                {
                    let name = props
                        .get("media.name")
                        .or_else(|| props.get("node.description"))
                        .or_else(|| props.get("node.name"))
                        .unwrap_or("Unnamed Stream");

                    nodes
                        .borrow_mut()
                        .push((client_id, name.to_string(), collect_hints(props)));
                }
            }
        })
        .register();

    // Exit when done
    let pending = Rc::new(RefCell::new(2i32));
    let _done_listener = core
        .add_listener_local()
        .done({
            let mainloop = mainloop.clone();
            move |_, _| {
                let mut p = pending.borrow_mut();
                *p -= 1;
                if *p == 0 {
                    mainloop.quit();
                }
            }
        })
        .register();
    core.sync(0)?;
    core.sync(0)?;

    mainloop.run();

    let data_dirs = icon::xdg_data_dirs();
    let themes = icon::icon_themes();
    let clients = clients.borrow();
    let mut apps: HashMap<u32, (String, Vec<String>)> = HashMap::new();
    for (client_id, name, hints) in nodes.take() {
        let Some((pid, client_hints)) = clients.get(&client_id) else {
            continue;
        };
        if *pid == own_pid {
            continue;
        }
        let entry = apps
            .entry(*pid)
            .or_insert_with(|| (name.clone(), Vec::new()));
        entry.0 = name;
        entry.1.extend(hints);
        entry.1.extend(client_hints.iter().cloned());
    }

    let mut apps: Vec<AudioApp> = apps
        .into_iter()
        .map(|(pid, (name, hints))| AudioApp {
            id: pid,
            name,
            icon: icon::get_icon(pid, &hints, &data_dirs, &themes),
        })
        .collect();
    apps.sort_by_key(|a| (a.name.to_lowercase(), a.id));
    Ok(apps)
}

/// Helper to create POD to configure stream
fn create_pod(rate: u32, channels: u32) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut info = AudioInfoRaw::new();
    info.set_format(AudioFormat::F32LE);
    info.set_rate(rate);
    info.set_channels(channels);

    let properties: Vec<Property> = info.into();
    let value = Value::Object(Object {
        type_: SpaTypes::ObjectParamFormat.as_raw(),
        id: ParamType::EnumFormat.as_raw(),
        properties,
    });

    let (pod_bytes, _) = PodSerializer::serialize(std::io::Cursor::new(Vec::new()), &value)
        .map_err(|e| format!("Failed to serialize audio pod: {e}"))?;
    Ok(pod_bytes.into_inner())
}

/// Capture audio using pipewire and write it to `prod`.
pub fn start_forwarding(
    pid: u32,
    cable_rate: u32,
    cable_channels: usize,
    mut prod: HeapProd<f32>,
    state: Arc<AtomicU8>,
) -> Result<(), Box<dyn Error>> {
    let (node_tx, node_rx) = mpsc::sync_channel::<Vec<f32>>(8);
    let (stop_tx, stop_rx) = channel::channel::<()>();

    // Spawn a thread to capture audio
    std::thread::spawn(move || {
        if let Err(e) =
            capture_audio_thread(pid, cable_rate, cable_channels as u32, node_tx, stop_rx)
        {
            log::error!("PipeWire capture thread failed: {e}");
        }
    });

    loop {
        // Check if not stopped
        if state.load(Ordering::Relaxed) == PlaybackState::Stopped as u8 {
            let _ = stop_tx.send(());
            break;
        }

        // Mix chunks from nodes into one chubby chunk
        let mut mixed: Option<Vec<f32>> = None;
        while let Ok(chunk) = node_rx.recv_timeout(Duration::from_millis(5)) {
            match mixed.as_mut() {
                None => mixed = Some(chunk),
                Some(mix) => {
                    let len = mix.len().max(chunk.len());
                    mix.resize(len, 0.0);
                    for (i, s) in chunk.into_iter().enumerate() {
                        mix[i] = (mix[i] + s).clamp(-1.0, 1.0);
                    }
                }
            }
        }

        if let Some(chunk) = mixed
            && !output::push_blocking(&mut prod, &chunk, &state)
        {
            let _ = stop_tx.send(());
            break;
        }
    }

    Ok(())
}

/// Thread to manage pipewire, listen to node changes and capture audio.
fn capture_audio_thread(
    pid: u32,
    rate: u32,
    channels: u32,
    node_tx: mpsc::SyncSender<Vec<f32>>,
    stop_rx: channel::Receiver<()>,
) -> Result<(), Box<dyn Error>> {
    pipewire::init();
    let mainloop = MainLoopRc::new(None)?;
    let context = ContextRc::new(&mainloop, None)?;
    let core = context.connect_rc(None)?;
    let registry = core.get_registry_rc()?;

    let clients: Rc<RefCell<HashMap<u32, u32>>> = Rc::new(RefCell::new(HashMap::new()));
    let nodes: Rc<RefCell<HashSet<u32>>> = Rc::new(RefCell::new(HashSet::new()));
    let streams: StreamMap = Rc::new(RefCell::new(HashMap::new()));

    let pod_bytes = create_pod(rate, channels)?;

    let _stop = stop_rx.attach(mainloop.loop_(), {
        let mainloop = mainloop.clone();
        move |_| mainloop.quit()
    });

    let _listener = registry
        .add_listener_local()
        .global({
            let clients = clients.clone();
            let nodes = nodes.clone();
            let streams = streams.clone();
            let core = core.clone();
            let node_tx = node_tx.clone();
            let pod_bytes = pod_bytes.clone();

            move |global| {
                let Some(props) = global.props else { return };

                match global.type_ {
                    // Filter for client that belongs to PID, needed for nodes
                    ObjectType::Client => {
                        let Some(client_pid) = props
                            .get("pipewire.sec.pid")
                            .and_then(|p| p.parse::<u32>().ok())
                        else {
                            return;
                        };

                        // Add client to list if it belongs to PID
                        if client_pid == pid {
                            clients.borrow_mut().insert(global.id, client_pid);
                        }
                    }

                    // When we find a node belonging to PID create a capture stream for it.
                    ObjectType::Node => {
                        if props.get("media.class") != Some("Stream/Output/Audio") {
                            return;
                        }
                        let Some(client_id) =
                            props.get("client.id").and_then(|id| id.parse::<u32>().ok())
                        else {
                            return;
                        };

                        // Check if client's PID is the one we need and insert node to hashset
                        if clients.borrow().get(&client_id).copied() != Some(pid) {
                            return;
                        }
                        if !nodes.borrow_mut().insert(global.id) {
                            return;
                        }

                        // Connect the stream to the node for capturing
                        let (stream, listener) =
                            match connect_stream(&core, global.id, &pod_bytes, node_tx.clone()) {
                                Ok(pair) => pair,
                                Err(e) => {
                                    log::warn!(
                                        "Failed to connect PipeWire stream to node {}: {e}",
                                        global.id
                                    );
                                    nodes.borrow_mut().remove(&global.id);
                                    return;
                                }
                            };

                        // Keep the stream and listener alive while the node exists
                        streams
                            .borrow_mut()
                            .insert(global.id, (stream, Box::new(listener)));
                    }

                    _ => {}
                }
            }
        })
        .global_remove({
            let clients = clients.clone();
            let nodes = nodes.clone();
            let streams = streams.clone();

            move |id| {
                nodes.borrow_mut().remove(&id);
                clients.borrow_mut().remove(&id);
                streams.borrow_mut().remove(&id);
            }
        })
        .register();

    // Sync with pipewire server and get initial state
    core.sync(0)?;

    mainloop.run();

    Ok(())
}

/// Helper to create and connect a stream to a node to capture the audio and send it to tx.
fn connect_stream(
    core: &CoreRc,
    node_id: u32,
    pod_bytes: &[u8],
    node_tx: mpsc::SyncSender<Vec<f32>>,
) -> Result<(StreamRc, Box<dyn Any>), Box<dyn Error>> {
    let stream = StreamRc::new(
        core.clone(),
        "open-soundboard-audio-capturer",
        properties! {
            *keys::MEDIA_TYPE => "Audio",
            *keys::MEDIA_CATEGORY => "Capture",
            *keys::MEDIA_ROLE => "Music",
        },
    )?;

    // Register a callback for new audio data on stream
    let listener = stream
        .add_local_listener::<()>()
        .process(move |stream, _| {
            // Get raw data from buffer
            let Some(mut buf) = stream.dequeue_buffer() else {
                return;
            };
            let datas = buf.datas_mut();
            let Some(data) = datas.first_mut() else {
                return;
            };
            let chunk_offset = data.chunk().offset() as usize;
            let chunk_size = data.chunk().size() as usize;
            let Some(bytes) = data.data() else {
                return;
            };

            // Extract audio from buffer into f32 samples
            let end = (chunk_offset + chunk_size).min(bytes.len());
            let samples = pcm::bytes_le_to_f32(&bytes[chunk_offset..end]);

            // Finally, send audio samples to node_tx
            if !samples.is_empty() {
                let _ = node_tx.try_send(samples);
            }
        })
        .register()
        .map_err(|e| format!("Failed to register stream listener: {e}"))?;

    // Connect the stream to the node for capturing
    let pod = Pod::from_bytes(pod_bytes).ok_or("Invalid audio pod bytes")?;
    stream.connect(
        Direction::Input,
        Some(node_id),
        StreamFlags::AUTOCONNECT | StreamFlags::MAP_BUFFERS,
        &mut [pod],
    )?;

    Ok((stream, Box::new(listener)))
}
