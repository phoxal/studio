// Included in the generated ARM64 Linux Host entry point.
fn serve_vm(application: phoxal::driver::Application) -> std::io::Result<()> {
    use socket2::{Domain, SockAddr, Socket, Type};
    use std::{
        fs::File,
        io::{self, Read},
        os::fd::OwnedFd,
    };

    let mut setup = [0];
    io::stdin().read_exact(&mut setup)?;
    match setup {
        [0] => phoxal::native::serve_driver_application(application),
        [1] => {
            let listener = Socket::new(Domain::VSOCK, Type::STREAM, None)?;
            listener.bind(&SockAddr::vsock(u32::MAX, 7331))?;
            listener.listen(1)?;
            let (socket, peer) = listener.accept()?;
            // The hypervisor endpoint has VMADDR_CID_HOST.
            if !peer.as_vsock_address().is_some_and(|(cid, _)| cid == 2) {
                return Err(io::Error::other("unexpected VM camera peer"));
            }
            drop(listener);
            phoxal::native::serve_driver_application_with_bulk(
                application,
                File::from(OwnedFd::from(socket)),
            )
        }
        _ => Err(io::Error::other("invalid Linux Host startup byte")),
    }
}
