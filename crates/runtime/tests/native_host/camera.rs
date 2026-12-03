use std::{
    env,
    io::{self, Read as _, Write as _},
    os::unix::net::{UnixListener, UnixStream},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use phoxal::native::{
    camera::{Format, Layout, Reader, Token},
    serve,
};
use phoxal_runtime::native::{Error, Host, camera::Publisher};

const WIDTH: u16 = 1920;
const HEIGHT: u16 = 1080;
const INTRINSICS: [f64; 4] = [960., 960., 959.5, 539.5];
const TIMEOUT: Duration = Duration::from_secs(3);
const REGION_PIXELS: u64 = 16 * 32;
const LATEST: u8 = 12;

fn rgb_layout() -> Layout {
    Layout::new(WIDTH, HEIGHT, Format::Rgb8, INTRINSICS).unwrap()
}

fn capture(pixels: &mut [u8], sequence: u8) {
    pixels.fill(sequence);
    for row in 300..316 {
        let offset = (row * usize::from(WIDTH) + 100 + usize::from(sequence)) * 3;
        for pixel in pixels[offset..offset + 32 * 3].as_chunks_mut::<3>().0 {
            *pixel = [255, 0, 0];
        }
    }
}

pub(super) fn child(sync_path: String) -> io::Result<()> {
    let mut reader = Reader::attach(io::stdin().lock())?;
    let mut sync = UnixStream::connect(sync_path)?;
    sync.set_read_timeout(Some(TIMEOUT))?;
    serve(io::stdin().lock(), io::stdout().lock(), |request| {
        let token = Token::decode(request)?;
        if token.sequence() == 1 {
            // The parent writes all the intervening frames before this reader starts.
            sync.write_all(&[1])?;
            sync.read_exact(&mut [0])?;
        }
        let start = Instant::now();
        let frame = reader.read(token)?;
        let read_ns = nanos(start.elapsed());
        assert_eq!(frame.layout, rgb_layout());
        assert_eq!(frame.layout.dimensions(), [WIDTH, HEIGHT]);
        assert_eq!(frame.layout.intrinsics(), INTRINSICS);
        assert_eq!(frame.layout.format(), Format::Rgb8);
        let started_detection = Instant::now();
        let mut region_pixels = 0u64;
        let background = [u8::try_from(token.sequence()).unwrap(); 3];
        let mut min_x = u64::MAX;
        let mut min_y = u64::MAX;
        let mut max_x = 0;
        let mut max_y = 0;
        for (index, &rgb) in frame.pixels.as_chunks::<3>().0.iter().enumerate() {
            if rgb == [255, 0, 0] {
                let x = index as u64 % u64::from(WIDTH);
                let y = index as u64 / u64::from(WIDTH);
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
                region_pixels += 1;
            } else if rgb != background {
                return Err(io::Error::other("unexpected RGB value"));
            }
        }
        let detection_ns = nanos(started_detection.elapsed());
        let values = [
            frame.pixels.len() as u64,
            frame.token.captured_at_ns(),
            region_pixels,
            min_x,
            min_y,
            max_x,
            max_y,
            read_ns,
            detection_ns,
        ];
        Ok(values.into_iter().flat_map(u64::to_le_bytes).collect())
    })
}

pub(super) fn qualify(mode_flag: &str) {
    let layout = rgb_layout();
    let source = Publisher::new(layout).unwrap();
    let rendezvous = tempfile::tempdir().unwrap();
    let path = rendezvous.path().join("sync");
    let listener = UnixListener::bind(&path).unwrap();
    listener.set_nonblocking(true).unwrap();
    let mut command = Command::new(env::current_exe().unwrap());
    command
        .args([mode_flag, "camera"])
        .arg(&path)
        .stderr(Stdio::inherit());
    let mut host = Host::start_with_camera(command, &source, TIMEOUT).unwrap();
    assert!(host.exchange_camera(TIMEOUT).unwrap().is_none());

    let clock = Instant::now();
    let mut sync = loop {
        match listener.accept() {
            Ok((stream, _)) => break stream,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                assert!(
                    clock.elapsed() < TIMEOUT,
                    "consumer did not attach to the camera"
                );
                thread::sleep(Duration::from_millis(2));
            }
            Err(error) => panic!("could not connect test consumer: {error}"),
        }
    };
    sync.set_nonblocking(false).unwrap();
    sync.set_read_timeout(Some(TIMEOUT)).unwrap();

    let mut pixels = vec![0; layout.byte_len()];
    capture(&mut pixels, 1);
    let first_capture_ns = nanos(clock.elapsed());
    assert_eq!(source.publish(first_capture_ns, &pixels).unwrap(), Some(1));
    let (first, latest_capture_ns) = thread::scope(|scope| {
        let reading = scope.spawn(|| host.exchange_camera(TIMEOUT).unwrap().unwrap());
        let mut ready = [0];
        sync.read_exact(&mut ready).unwrap();
        assert_eq!(ready, [1]);
        let mut capture_ns = 0;
        for sequence in 2..=LATEST {
            capture(&mut pixels, sequence);
            capture_ns = nanos(clock.elapsed());
            assert_eq!(
                source.publish(capture_ns, &pixels).unwrap(),
                Some(u64::from(sequence))
            );
        }
        sync.write_all(&[1]).unwrap();
        (reading.join().unwrap(), capture_ns)
    });
    verify(first, 1, first_capture_ns, layout);
    let (latest, reply) = host.exchange_camera(TIMEOUT).unwrap().unwrap();
    let age_at_reply_ns = nanos(clock.elapsed()) - latest_capture_ns;
    let [read_ns, detection_ns] = verify((latest, reply), LATEST, latest_capture_ns, layout);
    assert!(host.exchange_camera(TIMEOUT).unwrap().is_none());
    writeln!(
        io::stdout().lock(),
        "Camera {}x{} RGB8, {} bytes per frame, {} superseded frames. Latest capture to reply {:.3} ms, buffer read {:.3} ms, CPU detector {:.3} ms.",
        WIDTH,
        HEIGHT,
        layout.byte_len(),
        LATEST - 2,
        age_at_reply_ns as f64 / 1e6,
        read_ns as f64 / 1e6,
        detection_ns as f64 / 1e6
    )
    .unwrap();
    timed_out_subscribers_release_slots(mode_flag);
}

fn timed_out_subscribers_release_slots(mode_flag: &str) {
    let layout = Layout::new(2, 2, Format::Depth16, [2., 2., 0.5, 0.5]).unwrap();
    let camera = Publisher::new(layout).unwrap();
    for seq in 1..=2 {
        assert_eq!(camera.publish(seq, &[0; 8]).unwrap(), Some(seq));
        let mut command = Command::new(env::current_exe().unwrap());
        command
            .args([mode_flag, "camera-stall"])
            .stderr(Stdio::inherit());
        let mut host = Host::start_with_camera(command, &camera, TIMEOUT).unwrap();
        assert!(matches!(
            host.exchange_camera(Duration::from_millis(150)),
            Err(Error::Timeout)
        ));
        assert!(matches!(host.exchange_camera(TIMEOUT), Err(Error::Retired)));
    }
    // If both timed-out callbacks leaked their leases this arena would have no writable slot.
    assert_eq!(camera.publish(3, &[0; 8]).unwrap(), Some(3));
    assert_eq!(camera.publish(4, &[0; 8]).unwrap(), Some(4));
}

fn verify(
    (token, reply): (Token, Vec<u8>),
    sequence: u8,
    capture_ns: u64,
    layout: Layout,
) -> [u64; 2] {
    assert_eq!(token.sequence(), u64::from(sequence));
    assert_eq!(token.captured_at_ns(), capture_ns);
    assert_eq!(reply.len(), 72);
    let mut report = reply
        .as_chunks::<8>()
        .0
        .iter()
        .copied()
        .map(u64::from_le_bytes);
    assert_eq!(report.next(), Some(layout.byte_len() as u64));
    assert_eq!(report.next(), Some(capture_ns));
    assert_eq!(report.next(), Some(REGION_PIXELS));
    assert_eq!(report.next(), Some(100 + u64::from(sequence)));
    assert_eq!(report.next(), Some(300));
    assert_eq!(report.next(), Some(131 + u64::from(sequence)));
    assert_eq!(report.next(), Some(315));
    [report.next().unwrap(), report.next().unwrap()]
}

fn nanos(duration: Duration) -> u64 {
    u64::try_from(duration.as_nanos()).unwrap()
}
