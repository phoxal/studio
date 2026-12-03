//! Private local transport for Run Stop acknowledgments.
#[cfg(not(unix))]
pub(crate) struct Transport;

#[cfg(not(unix))]
impl Transport {
    pub(crate) fn open(_: &'static str) -> Result<Self, String> {
        Err("Run Stop transport is unavailable on this platform".into())
    }

    pub(crate) fn deliver_stop(&self, _: u64) -> Result<(), String> {
        Err("Run Stop transport is unavailable on this platform".into())
    }
}

#[cfg(unix)]
pub(crate) use unix::Transport;

#[cfg(unix)]
mod unix {
    use std::{
        fs::Permissions,
        os::unix::fs::PermissionsExt,
        time::{Duration, Instant},
    };
    use zenoh::{
        Config, Session, Wait,
        handlers::FifoChannel,
        pubsub::{Publisher, Subscriber},
        qos::CongestionControl,
        sample::Sample,
    };

    const TIMEOUT: Duration = Duration::from_secs(1);

    pub(crate) struct Transport {
        publisher: Publisher<'static>,
        subscriber: Subscriber<zenoh::handlers::FifoChannelHandler<Sample>>,
        _sender: Session,
        _receiver: Session,
        _socket_directory: tempfile::TempDir,
    }

    fn session(key: &str, endpoint: &str) -> Result<Session, String> {
        let mut config = Config::default();
        for (path, value) in [
            ("mode", "\"peer\""),
            ("scouting/multicast/enabled", "false"),
            ("scouting/gossip/enabled", "false"),
            ("connect/timeout_ms", "1000"),
            ("connect/exit_on_failure", "true"),
            ("listen/endpoints", "[]"),
        ] {
            config
                .insert_json5(path, value)
                .map_err(|error| error.to_string())?;
        }
        let value = serde_json::to_string(&[endpoint]).map_err(|error| error.to_string())?;
        config
            .insert_json5(key, &value)
            .map_err(|error| error.to_string())?;
        zenoh::open(config)
            .wait()
            .map_err(|error| error.to_string())
    }

    impl Transport {
        pub(crate) fn open(key: &'static str) -> Result<Self, String> {
            let socket_directory = tempfile::Builder::new()
                .prefix("px-run-")
                .permissions(Permissions::from_mode(0o700))
                .tempdir()
                .map_err(|error| error.to_string())?;
            let socket = socket_directory.path().join("s");
            let endpoint = format!("unixsock-stream/{}", socket.display());
            let receiver = session("listen/endpoints", &endpoint)?;
            let subscriber = receiver
                .declare_subscriber(key)
                .with(FifoChannel::new(1))
                .wait()
                .map_err(|error| error.to_string())?;
            let sender = session("connect/endpoints", &endpoint)?;
            let publisher = sender
                .declare_publisher(key)
                .congestion_control(CongestionControl::Block)
                .express(true)
                .wait()
                .map_err(|error| error.to_string())?;
            let deadline = Instant::now() + TIMEOUT;
            while !publisher
                .matching_status()
                .wait()
                .map_err(|error| error.to_string())?
                .matching()
            {
                if Instant::now() >= deadline {
                    return Err("Run Stop subscription did not become ready".into());
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            Ok(Self {
                publisher,
                subscriber,
                _sender: sender,
                _receiver: receiver,
                _socket_directory: socket_directory,
            })
        }

        pub(crate) fn deliver_stop(&self, epoch: u64) -> Result<(), String> {
            let bytes = epoch.to_le_bytes();
            self.publisher
                .put(bytes.to_vec())
                .wait()
                .map_err(|error| error.to_string())?;
            let message = self
                .subscriber
                .recv_timeout(TIMEOUT)
                .map_err(|error| error.to_string())?
                .ok_or("The Run Stop request did not reach its management session")?;
            if message.payload().to_bytes().as_ref() != bytes {
                return Err("Invalid Run Stop request on the management session".into());
            }
            Ok(())
        }
    }
}
