use std::{
    error::Error,
    io::{Read, Write},
    process, thread,
    time::{Duration, Instant},
};
use zenoh::{
    Config, Wait,
    bytes::ZBytes,
    qos::{CongestionControl, Priority},
};

type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;
const FRAME_BYTES: usize = 1920 * 1080 * 5;
const PROCESS_TIMEOUT: Duration = Duration::from_secs(2);

fn session(address: &str, listen: bool) -> Result<zenoh::Session> {
    let mut config = Config::default();
    config.insert_json5("scouting/multicast/enabled", "false")?;
    config.insert_json5("scouting/gossip/enabled", "false")?;
    config.insert_json5("mode", "\"peer\"")?;
    let key = if listen {
        "listen/endpoints"
    } else {
        "connect/endpoints"
    };
    config.insert_json5(key, &format!("[\"tcp/{address}\"]"))?;
    Ok(zenoh::open(config).wait()?)
}

fn publisher<'a>(
    session: &'a zenoh::Session,
    key: &'static str,
    qos: bool,
    bulk: bool,
) -> Result<zenoh::pubsub::Publisher<'a>> {
    let mut builder = session
        .declare_publisher(key)
        .congestion_control(CongestionControl::Block);
    if qos {
        builder = builder
            .priority(if bulk {
                Priority::Background
            } else {
                Priority::RealTime
            })
            .express(!bulk);
    }
    Ok(builder.wait()?)
}

fn ready(publisher: &zenoh::pubsub::Publisher, wait: Duration) -> Result<()> {
    let deadline = Instant::now() + wait;
    while !publisher.matching_status().wait()?.matching() {
        if Instant::now() >= deadline {
            return Err("no matching subscriber".into());
        }
        thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

fn packet(epoch: u64, seq: u64) -> Vec<u8> {
    let mut packet = Vec::with_capacity(16);
    packet.extend(epoch.to_le_bytes());
    packet.extend(seq.to_le_bytes());
    packet
}

fn header(payload: &ZBytes) -> Result<(u64, u64)> {
    let mut stream = payload.reader();
    let mut field = [0; 8];
    stream.read_exact(&mut field)?;
    let epoch = u64::from_le_bytes(field);
    stream.read_exact(&mut field)?;
    Ok((epoch, u64::from_le_bytes(field)))
}

fn usage() -> String {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .map(|status| {
            status
                .lines()
                .filter(|line| line.starts_with("VmRSS:") || line.starts_with("VmHWM:"))
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_else(|| format!("pid={}", process::id()))
}

fn node(
    camera: &zenoh::Session,
    control: &zenoh::Session,
    management_plane: &zenoh::Session,
    qos: bool,
    delay: u64,
    epoch: u64,
) -> Result<()> {
    let frames = camera.declare_subscriber("lab/frame").wait()?;
    let frame_ack = publisher(camera, "lab/frameack", qos, true)?;
    let commands = control.declare_subscriber("lab/command").wait()?;
    let management = management_plane
        .declare_subscriber("lab/management")
        .wait()?;
    let ack = publisher(control, "lab/commandack", qos, false)?;
    let pong = publisher(management_plane, "lab/managementack", qos, false)?;
    let state = publisher(control, "lab/state", qos, false)?;
    let event = publisher(control, "lab/event", qos, false)?;
    println!("ready epoch={epoch} pid={}", process::id());
    thread::scope(|scope| {
        scope.spawn(move || -> Result<()> {
            loop {
                let frame = frames.recv()?;
                let (_, seq) = header(frame.payload())?;
                if frame.payload().len() != 16 + FRAME_BYTES {
                    return Err("wrong frame size".into());
                }
                let mut stream = frame.payload().reader();
                let mut header = [0; 16];
                stream.read_exact(&mut header)?;
                let mut pixels = [0; 16384];
                let mut remaining = FRAME_BYTES;
                while remaining > 0 {
                    let len = remaining.min(pixels.len());
                    stream.read_exact(&mut pixels[..len])?;
                    if pixels[0] != 0xbf || pixels[len - 1] != 0xbf {
                        return Err("bad payload".into());
                    }
                    remaining -= len;
                }
                if delay > 0 {
                    thread::sleep(Duration::from_millis(delay));
                }
                frame_ack.put(packet(epoch, seq)).wait()?;
            }
        });
        scope.spawn(move || -> Result<()> {
            let mut last = 0;
            loop {
                let msg = commands.recv()?;
                let (request_epoch, seq) = header(msg.payload())?;
                let fresh = request_epoch == epoch && seq > last;
                if fresh {
                    last = seq;
                }
                ack.put(packet(u64::from(fresh), seq)).wait()?;
                if fresh {
                    state.put(packet(epoch, seq)).wait()?;
                    if seq % 5 == 0 {
                        event.put(packet(epoch, seq)).wait()?;
                    }
                }
            }
        });
        let mut status = Instant::now();
        loop {
            if let Some(msg) = management.recv_timeout(Duration::from_millis(500))? {
                let (_, seq) = header(msg.payload())?;
                pong.put(packet(epoch, seq)).wait()?;
            }
            if status.elapsed() >= Duration::from_secs(1) {
                println!("memory {}", usage());
                status = Instant::now();
            }
        }
    })
}

fn frames(
    session: &zenoh::Session,
    qos: bool,
    run: Duration,
    hz: u64,
    start: Instant,
) -> Result<()> {
    let publisher = publisher(session, "lab/frame", qos, true)?;
    let replies = session.declare_subscriber("lab/frameack").wait()?;
    ready(&publisher, Duration::from_secs(10))?;
    let pixels = ZBytes::from(vec![0xbf; FRAME_BYTES]);
    thread::sleep(start.saturating_duration_since(Instant::now()));
    let mut index = 0;
    while start.elapsed() < run {
        index += 1;
        let before = Instant::now();
        let mut bytes = ZBytes::writer();
        bytes.write_all(&packet(1, index))?;
        bytes.append(pixels.clone());
        publisher.put(bytes.finish()).wait()?;
        let Some(reply) = replies.recv_timeout(PROCESS_TIMEOUT)? else {
            println!("lost,frame,{index}");
            continue;
        };
        let (_, seq) = header(reply.payload())?;
        if seq == index {
            println!("metric,frame,{index},{}", before.elapsed().as_micros());
        } else {
            println!("lost,frame,{index}");
        }
        if hz > 0 {
            let next = start + Duration::from_nanos(index * 1_000_000_000 / hz);
            thread::sleep(next.saturating_duration_since(Instant::now()));
        }
    }
    println!("sent,frame,{index}");
    Ok(())
}

fn messages(
    session: &zenoh::Session,
    qos: bool,
    run: Duration,
    kind: &'static str,
    gap: u64,
    start: Instant,
) -> Result<()> {
    let command = kind == "command";
    let (key, reply) = if command {
        ("lab/command", "lab/commandack")
    } else {
        ("lab/management", "lab/managementack")
    };
    let sender = publisher(session, key, qos, false)?;
    let receiver = session.declare_subscriber(reply).wait()?;
    let state_events = if command && std::env::var_os("PXVM_STALL_STATE").is_none() {
        Some((
            session.declare_subscriber("lab/state").wait()?,
            session.declare_subscriber("lab/event").wait()?,
        ))
    } else {
        None
    };
    let _undrained = if command && std::env::var_os("PXVM_STALL_STATE").is_some() {
        let subscriber = session
            .declare_subscriber("lab/state")
            .with(zenoh::handlers::FifoChannel::new(64))
            .wait()?;
        Some(subscriber)
    } else {
        None
    };
    ready(&sender, Duration::from_secs(10))?;
    thread::sleep(start.saturating_duration_since(Instant::now()));
    let mut index = 0;
    let mut fresh = 0;
    while start.elapsed() < run {
        index += 1;
        let before = Instant::now();
        let epoch = if command && index % 17 == 0 { 0 } else { 1 };
        sender.put(packet(epoch, index)).wait()?;
        let deadline = before + Duration::from_millis(500);
        let mut matched = false;
        while let Some(reply) =
            receiver.recv_timeout(deadline.saturating_duration_since(Instant::now()))?
        {
            let (accepted, seq) = header(reply.payload())?;
            if seq != index {
                continue;
            }
            println!("metric,{kind},{index},{}", before.elapsed().as_micros());
            if command {
                if accepted == 1 {
                    fresh += 1;
                }
                if (epoch == 1) != (accepted == 1) {
                    println!("unexpected,{index},{epoch},{accepted}");
                }
            }
            matched = true;
            break;
        }
        if !matched {
            println!("lost,{kind},{index}");
        }
        if let Some((state, event)) = &state_events {
            while let Ok(Some(reply)) = state.try_recv() {
                let (_, seq) = header(reply.payload())?;
                println!("delivered,state,{seq}");
            }
            while let Ok(Some(reply)) = event.try_recv() {
                let (_, seq) = header(reply.payload())?;
                println!("delivered,event,{seq}");
            }
        }
        thread::sleep(
            (before + Duration::from_millis(gap)).saturating_duration_since(Instant::now()),
        );
    }
    println!("sent,{kind},{index}");
    if command {
        println!("fresh,command,{fresh}");
    }
    Ok(())
}

fn reconnect(session: &zenoh::Session, epoch: u64, seconds: u64) -> Result<()> {
    let publisher = publisher(session, "lab/command", true, false)?;
    let responses = session.declare_subscriber("lab/commandack").wait()?;
    ready(&publisher, Duration::from_secs(10))?;
    let start = Instant::now();
    let packets = [epoch, epoch + 1];
    let mut seq = 0;
    while start.elapsed() < Duration::from_secs(seconds) {
        seq += 1;
        let candidate = packets[(seq % 2) as usize];
        let before = Instant::now();
        publisher.put(packet(candidate, seq)).wait()?;
        let result = responses.recv_timeout(Duration::from_millis(400))?;
        match result {
            Some(ack) => {
                let (accepted, response) = header(ack.payload())?;
                println!(
                    "epoch,{},{seq},{candidate},{accepted},{response}",
                    start.elapsed().as_millis()
                );
            }
            None => println!("outage,{},{seq},{candidate}", start.elapsed().as_millis()),
        }
        thread::sleep(
            (before + Duration::from_millis(150)).saturating_duration_since(Instant::now()),
        );
    }
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().collect();
    let action = &args[1];
    let qos = args[4] == "qos";
    let listener = action == "node";
    let control = session(&args[2], listener)?;
    if action == "reconnect" {
        return reconnect(&control, args[5].parse()?, args[6].parse()?);
    }
    let alternate = if args[2] == args[3] {
        None
    } else {
        Some(session(&args[3], listener)?)
    };
    let camera = alternate.as_ref().unwrap_or(&control);
    let separate_management = if let Some(address) = args.get(7) {
        Some(session(address, listener)?)
    } else {
        None
    };
    let management_plane = separate_management.as_ref().unwrap_or(&control);
    if listener {
        return node(
            camera,
            &control,
            management_plane,
            qos,
            args[5].parse()?,
            args[6].parse()?,
        );
    }
    let run = Duration::from_secs(args[5].parse()?);
    let hz = args[6].parse()?;
    let start = Instant::now() + Duration::from_secs(3);
    thread::scope(|scope| {
        let a = scope.spawn(|| frames(camera, qos, run, hz, start));
        let b = scope.spawn(|| messages(&control, qos, run, "command", 20, start));
        let c = scope.spawn(|| messages(management_plane, qos, run, "management", 50, start));
        a.join().unwrap()?;
        b.join().unwrap()?;
        c.join().unwrap()?;
        Ok(())
    })
}
