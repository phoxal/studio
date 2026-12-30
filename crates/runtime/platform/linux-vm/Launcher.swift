import CryptoKit
import Darwin
import Foundation
import Virtualization

private struct LaunchError: Error, CustomStringConvertible {
    let description: String

    init(_ description: String) {
        self.description = description
    }
}

#if !PHOXAL_LAUNCHER_TESTS
@main
#endif
struct Launcher {
    @MainActor static func main() async {
        do {
            try await run()
        } catch {
            FileHandle.standardError.write(Data("Linux Host VM: \(error)\n".utf8))
            exit(1)
        }
    }

    @MainActor private static func run() async throws {
        let arguments = CommandLine.arguments
        if arguments.count == 6 && arguments[1] == "bootstrap" {
            let urls = arguments[2...5].map { URL(fileURLWithPath: $0) }
            try await bootstrap(disk: urls[0], efi: urls[1], seed: urls[2], log: urls[3])
            return
        }
        if arguments.count == 4 && arguments[1] == "digest" {
            try digest(arguments[2...3].map { URL(fileURLWithPath: $0) })
            return
        }
        if arguments.count == 5 && ["provision", "provision-pi-toolchain"].contains(arguments[1]) {
            let urls = arguments[2...4].map { URL(fileURLWithPath: $0) }
            try await provision(disk: urls[0], efi: urls[1], request: urls[2], piToolchain: arguments[1] == "provision-pi-toolchain")
            return
        }
        if arguments.count == 6 && arguments[1] == "provision-pi-sysroot" {
            let urls = arguments[2...5].map { URL(fileURLWithPath: $0) }
            try await provision(
                disk: urls[0], efi: urls[1], request: urls[2], piToolchain: false, targetDisk: urls[3]
            )
            return
        }
        if arguments.count == 7 && arguments[1] == "acquire" {
            let urls = arguments.dropFirst(2).map { URL(fileURLWithPath: $0) }
            try await cargo(
                disk: urls[0], efi: urls[1], writable: urls[2], input: urls[3], output: urls[4],
                job: .acquire, sysroot: nil
            )
            return
        }
        if (arguments.count == 8 || arguments.count == 9) && arguments[1] == "build" {
            let urls = arguments.dropFirst(2).map { URL(fileURLWithPath: $0) }
            try await cargo(
                disk: urls[0], efi: urls[1], writable: urls[2], input: urls[3], output: urls[4],
                job: .build(dependencies: urls[5]), sysroot: urls.count == 7 ? urls[6] : nil
            )
            return
        }
        if arguments.count > 1 && arguments[1] == "run-pi" {
            guard arguments.count == 6 || arguments.count == 7 else {
                throw LaunchError("expected a Pi guest disk, EFI store, application disk, sysroot disk, and optional bulk socket")
            }
            let urls = arguments[2...5].map { URL(fileURLWithPath: $0) }
            try await runApplication(
                disk: urls[0], efi: urls[1], application: urls[2], sysroot: urls[3],
                bulk: arguments.count == 7 ? arguments[6] : nil
            )
            return
        }
        guard arguments.count == 4 || arguments.count == 5 else {
            throw LaunchError("expected a guest disk, EFI store, application disk, and optional bulk socket")
        }
        let urls = arguments[1...3].map { URL(fileURLWithPath: $0) }
        try await runApplication(
            disk: urls[0], efi: urls[1], application: urls[2], sysroot: nil,
            bulk: arguments.count == 5 ? arguments[4] : nil
        )
    }

    @MainActor private static func runApplication(
        disk: URL, efi: URL, application: URL, sysroot: URL?, bulk: String?
    ) async throws {
        let localBulk = try bulk.map { try connectLocal($0) }
        defer {
            if let localBulk { close(localBulk) }
        }
        let configuration = try configuration(
            disk: disk, efi: efi, payload: application, identifier: "phoxal-application",
            piSysroot: sysroot
        )
        try configuration.validate()
        let vm = VZVirtualMachine(configuration: configuration)
        try await start(vm)
        do {
            guard let socket = vm.socketDevices.first as? VZVirtioSocketDevice else {
                throw LaunchError("guest has no VirtIO socket")
            }
            let deadline = ContinuousClock.now + .seconds(45)
            let control = try await connect(socket, port: 7330, in: vm, deadline: deadline)
            defer { control.close() }
            let controlFd = try blockingDescriptor(control)
            signal(SIGPIPE, SIG_IGN)
            var setup: UInt8 = localBulk == nil ? 0 : 1
            guard write(controlFd, &setup, 1) == 1 else {
                throw LaunchError("cannot configure the guest control stream")
            }
            if let localBulk {
                let guestBulk = try await connect(socket, port: 7331, in: vm, deadline: deadline)
                defer { guestBulk.close() }
                let guestFd = try blockingDescriptor(guestBulk)
                await relay(control: controlFd, bulk: (localBulk, guestFd))
            } else {
                await relay(control: controlFd, bulk: nil)
            }
        } catch {
            if vm.canStop { try? await stop(vm) }
            throw error
        }
        if vm.canStop { try await stop(vm) }
    }

    @MainActor private static func bootstrap(disk: URL, efi: URL, seed: URL, log: URL) async throws {
        _ = try VZEFIVariableStore(creatingVariableStoreAt: efi)
        let configuration = try configuration(
            disk: disk, efi: efi, payload: seed, identifier: "phoxal-bootstrap"
        )
        let network = try attachNetwork(to: configuration)
        defer { try? network.close() }
        let console = try FileHandle(forWritingTo: log)
        defer { try? console.close() }
        let serial = VZVirtioConsoleDeviceSerialPortConfiguration()
        serial.attachment = VZFileHandleSerialPortAttachment(
            fileHandleForReading: nil, fileHandleForWriting: console
        )
        configuration.serialPorts = [serial]
        try configuration.validate()
        let vm = VZVirtualMachine(configuration: configuration)
        try await start(vm)
        let deadline = ContinuousClock.now + .seconds(260)
        while vm.state != .stopped && vm.state != .error && ContinuousClock.now < deadline {
            try await Task.sleep(for: .milliseconds(100))
        }
        let reader = try FileHandle(forReadingFrom: log)
        defer { try? reader.close() }
        let size = try reader.seekToEnd()
        try reader.seek(toOffset: size > 128 * 1024 ? size - 128 * 1024 : 0)
        let text = String(decoding: try reader.read(upToCount: 128 * 1024) ?? Data(), as: UTF8.self)
        if vm.state == .stopped && text.replacingOccurrences(of: "\r", with: "").split(separator: "\n")
            .contains("PHOXAL_SEED_READY") { return }
        if vm.canStop { try? await stop(vm) }
        throw LaunchError("Ubuntu seed setup failed\n\(text.suffix(12_000))")
    }

    private static func digest(_ files: [URL]) throws {
        var hash = SHA256()
        for path in files {
            let file = path.resolvingSymlinksInPath()
            let size = try file.resourceValues(forKeys: [.fileSizeKey]).fileSize
            guard let size, size >= 0 else {
                throw LaunchError("cannot size the Linux seed file")
            }
            var length = UInt64(size).littleEndian
            withUnsafeBytes(of: &length) { hash.update(bufferPointer: $0) }
            let handle = try FileHandle(forReadingFrom: file)
            defer { try? handle.close() }
            while let data = try handle.read(upToCount: 1024 * 1024), !data.isEmpty {
                hash.update(data: data)
            }
        }
        FileHandle.standardOutput.write(Data(hash.finalize()))
    }

    @MainActor private static func provision(
        disk: URL, efi: URL, request: URL, piToolchain: Bool, targetDisk: URL? = nil
    ) async throws {
        let identifier = if targetDisk != nil { "phoxal-pi-native" }
            else if piToolchain { "phoxal-toolchain" }
            else { "phoxal-provision" }
        let configuration = try configuration(disk: disk, efi: efi, payload: request, identifier: identifier)
        if let targetDisk {
            let attachment = try VZDiskImageStorageDeviceAttachment(url: targetDisk, readOnly: false)
            let device = VZVirtioBlockDeviceConfiguration(attachment: attachment)
            device.blockDeviceIdentifier = "phoxal-pi-sysroot"
            configuration.storageDevices.append(device)
        }
        let network = piToolchain ? nil : try attachNetwork(to: configuration)
        defer { try? network?.close() }
        try configuration.validate()
        let vm = VZVirtualMachine(configuration: configuration)
        try await start(vm)
        do {
            guard let socket = vm.socketDevices.first as? VZVirtioSocketDevice else {
                throw LaunchError("provisioning guest has no VirtIO socket")
            }
            let connection = try await connect(socket, port: 7332, in: vm, deadline: .now + .seconds(45))
            let fd = try blockingDescriptor(connection)
            let result = try await readProvisioningResult(fd)
            connection.close()
            guard !result.isEmpty else {
                throw LaunchError("Ubuntu provisioning service closed its socket before reporting a result")
            }
            guard result.starts(with: Data("OK\n".utf8)) else {
                throw LaunchError(String(decoding: result, as: UTF8.self))
            }
            if piToolchain {
                try await waitForShutdown(vm, seconds: 45)
            } else {
                try await shutDown(vm)
            }
            FileHandle.standardOutput.write(result)
        } catch {
            if vm.canStop { try? await stop(vm) }
            throw error
        }
    }

    // macOS keeps DHCP reservations after a disposable guest stops. Reuse the
    // first available address across launches, including separate Studio processes.
    // The kernel releases an exclusive lock even when a build is cancelled by killing the launcher.
    @MainActor static func attachNetwork(
        to configuration: VZVirtualMachineConfiguration,
        in directory: URL = FileManager.default.temporaryDirectory
    ) throws -> FileHandle {
        let root = directory.resolvingSymlinksInPath()
        let prefix = Array(SHA256.hash(data: Data("phoxal-vz/\(root.path)".utf8)).prefix(4))
        for slot in UInt8.min...UInt8.max {
            let path = root.appendingPathComponent("phoxal-vz-\(slot).lock").path
            let fd = open(path, O_CREAT | O_RDWR | O_EXLOCK | O_NONBLOCK | O_CLOEXEC | O_NOFOLLOW, 0o600)
            if fd < 0 {
                if errno == EWOULDBLOCK { continue }
                throw LaunchError("Cannot reserve a build network address: \(String(cString: strerror(errno)))")
            }
            let device = VZVirtioNetworkDeviceConfiguration()
            device.macAddress = VZMACAddress(ethernetAddress: ether_addr(
                octet: (0x02, prefix[0], prefix[1], prefix[2], prefix[3], slot)
            ))
            device.attachment = VZNATNetworkDeviceAttachment()
            configuration.networkDevices = [device]
            return FileHandle(fileDescriptor: fd, closeOnDealloc: true)
        }
        throw LaunchError("All build network addresses are in use. Wait for another build to finish.")
    }

    private enum CargoJob {
        case acquire
        case build(dependencies: URL)

        var writableIdentifier: String {
            switch self {
            case .acquire: "phoxal-acquire"
            case .build: "phoxal-build"
            }
        }
    }

    @MainActor private static func cargo(
        disk: URL, efi: URL, writable: URL, input: URL, output: URL, job: CargoJob, sysroot: URL?
    ) async throws {
        let configuration = try configuration(
            disk: disk, efi: efi, payload: writable, identifier: job.writableIdentifier, writablePayload: true,
            piSysroot: sysroot
        )
        let network: FileHandle?
        switch job {
        case .acquire:
            network = try attachNetwork(to: configuration)
        case .build(let dependencies):
            network = nil
            let attachment = try VZDiskImageStorageDeviceAttachment(url: dependencies, readOnly: true)
            let dependencyDevice = VZVirtioBlockDeviceConfiguration(attachment: attachment)
            dependencyDevice.blockDeviceIdentifier = "phoxal-dependencies"
            configuration.storageDevices.append(dependencyDevice)
        }
        defer { try? network?.close() }
        let files = VZVirtioFileSystemDeviceConfiguration(tag: "phoxal-input")
        files.share = VZSingleDirectoryShare(directory: VZSharedDirectory(url: input, readOnly: true))
        configuration.directorySharingDevices = [files]
        try configuration.validate()
        let vm = VZVirtualMachine(configuration: configuration)
        try await start(vm)
        do {
            guard let socket = vm.socketDevices.first as? VZVirtioSocketDevice else {
                throw LaunchError("Linux builder has no VirtIO socket")
            }
            let connection = try await connect(socket, port: 7333, in: vm, deadline: .now + .seconds(45))
            defer { connection.close() }
            try await receiveBuild(try blockingDescriptor(connection), at: output)
            // The guest unmounts the Cargo disk before reporting success. Its root is disposable.
            if vm.canStop { try await stop(vm) }
        } catch {
            if vm.canStop { try? await stop(vm) }
            throw error
        }
    }

    // Virtualization delivers these callbacks on the same queue that operates the VM.
    @MainActor private static func start(_ vm: VZVirtualMachine) async throws {
        try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
            vm.start(completionHandler: { result in continuation.resume(with: result) })
        }
    }

    @MainActor private static func stop(_ vm: VZVirtualMachine) async throws {
        try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
            vm.stop(completionHandler: { error in
                if let error {
                    continuation.resume(throwing: error)
                } else {
                    continuation.resume()
                }
            })
        }
    }

    @MainActor private static func shutDown(_ vm: VZVirtualMachine) async throws {
        try vm.requestStop()
        try await waitForShutdown(vm, seconds: 20)
    }

    @MainActor private static func waitForShutdown(_ vm: VZVirtualMachine, seconds: Int) async throws {
        let deadline = ContinuousClock.now + .seconds(seconds)
        while vm.state != .stopped && ContinuousClock.now < deadline {
            try await Task.sleep(for: .milliseconds(50))
        }
        guard vm.state == .stopped else { throw LaunchError("Linux guest did not shut down") }
    }

    private static func receiveBuild(_ fd: Int32, at output: URL) async throws {
        try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
            DispatchQueue.global().async {
                do {
                    let handle = try FileHandle(forWritingTo: output)
                    defer { try? handle.close() }
                    var bytes = [UInt8](repeating: 0, count: 256 * 1024)
                    var size = 0
                    while true {
                        let count = read(fd, &bytes, bytes.count)
                        if count < 0 && errno == EINTR { continue }
                        guard count >= 0 else { throw LaunchError("Linux build result stream failed") }
                        if count == 0 { break }
                        size += count
                        guard size <= 68 * 1024 * 1024 else { throw LaunchError("Linux build result exceeds its size limit") }
                        try handle.write(contentsOf: Data(bytes.prefix(count)))
                    }
                    guard size > 0 else { throw LaunchError("Linux Cargo service closed its socket before reporting a result") }
                    continuation.resume()
                } catch {
                    continuation.resume(throwing: error)
                }
            }
        }
    }

    @MainActor private static func configuration(
        disk: URL, efi: URL, payload: URL, identifier: String, writablePayload: Bool = false,
        piSysroot: URL? = nil
    ) throws -> VZVirtualMachineConfiguration {
        let configuration = VZVirtualMachineConfiguration()
        let boot = VZEFIBootLoader()
        boot.variableStore = VZEFIVariableStore(url: efi)
        configuration.bootLoader = boot
        configuration.platform = VZGenericPlatformConfiguration()
        configuration.cpuCount = 2
        configuration.memorySize = 2 * 1024 * 1024 * 1024
        configuration.entropyDevices = [VZVirtioEntropyDeviceConfiguration()]
        configuration.socketDevices = [VZVirtioSocketDeviceConfiguration()]
        let root = try VZDiskImageStorageDeviceAttachment(url: disk, readOnly: false)
        let image = try VZDiskImageStorageDeviceAttachment(url: payload, readOnly: !writablePayload)
        let companion = VZVirtioBlockDeviceConfiguration(attachment: image)
        companion.blockDeviceIdentifier = identifier
        configuration.storageDevices = [VZVirtioBlockDeviceConfiguration(attachment: root), companion]
        if let piSysroot {
            let attachment = try VZDiskImageStorageDeviceAttachment(url: piSysroot, readOnly: true)
            let device = VZVirtioBlockDeviceConfiguration(attachment: attachment)
            device.blockDeviceIdentifier = "phoxal-pi-sysroot"
            configuration.storageDevices.append(device)
        }
        return configuration
    }

    private static func readProvisioningResult(_ fd: Int32) async throws -> Data {
        try await withCheckedThrowingContinuation { continuation in
            DispatchQueue.global().async {
                var result = Data()
                var bytes = [UInt8](repeating: 0, count: 8 * 1024)
                while result.count <= 1024 * 1024 {
                    let count = read(fd, &bytes, bytes.count)
                    if count < 0 && errno == EINTR { continue }
                    if count < 0 {
                        continuation.resume(throwing: LaunchError("cannot read the guest package manifest"))
                        return
                    }
                    if count == 0 {
                        continuation.resume(returning: result)
                        return
                    }
                    result.append(contentsOf: bytes.prefix(count))
                }
                continuation.resume(throwing: LaunchError("guest package manifest exceeds 1 MiB"))
            }
        }
    }

    @MainActor private static func connect(
        _ socket: VZVirtioSocketDevice, port: UInt32, in vm: VZVirtualMachine,
        deadline: ContinuousClock.Instant
    ) async throws -> VZVirtioSocketConnection {
        while vm.state == .running && ContinuousClock.now < deadline {
            // Use the completion handler so the connection stays on the VM's main queue.
            var connection: VZVirtioSocketConnection?
            await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
                socket.connect(toPort: port) { result in
                    connection = try? result.get()
                    continuation.resume()
                }
            }
            if let connection {
                return connection
            }
            try await Task.sleep(for: .milliseconds(50))
        }
        throw LaunchError("guest socket on port \(port) did not become ready")
    }

    private static func blockingDescriptor(_ connection: VZVirtioSocketConnection) throws -> Int32 {
        let descriptor = connection.fileDescriptor
        let flags = fcntl(descriptor, F_GETFL)
        guard flags >= 0, fcntl(descriptor, F_SETFL, flags & ~O_NONBLOCK) == 0 else {
            throw LaunchError("cannot configure the guest socket")
        }
        return descriptor
    }

    private static func connectLocal(_ path: String) throws -> Int32 {
        var address = sockaddr_un()
        address.sun_family = sa_family_t(AF_UNIX)
        let pathBytes = path.utf8CString
        guard pathBytes.count <= MemoryLayout.size(ofValue: address.sun_path) else {
            throw LaunchError("local bulk socket path is too long")
        }
        withUnsafeMutableBytes(of: &address.sun_path) { buffer in
            pathBytes.withUnsafeBytes { buffer.copyBytes(from: $0) }
        }
        let length = MemoryLayout<sockaddr_un>.size
        address.sun_len = UInt8(length)
        let fd = socket(AF_UNIX, SOCK_STREAM, 0)
        guard fd >= 0 else { throw LaunchError("cannot open the local bulk socket") }
        let result = withUnsafePointer(to: &address) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                Darwin.connect(fd, $0, socklen_t(length))
            }
        }
        guard result == 0 else {
            close(fd)
            throw LaunchError("cannot connect the local bulk socket")
        }
        return fd
    }

    private static func relay(control: Int32, bulk: (Int32, Int32)?) async {
        // The input and output descriptors refer to the same Studio socket.
        var lanes = [(STDIN_FILENO, control, 16 * 1024), (control, STDOUT_FILENO, 16 * 1024)]
        if let (source, destination) = bulk {
            lanes.append((source, destination, 256 * 1024))
            lanes.append((destination, source, 256 * 1024))
        }

        await withCheckedContinuation { continuation in
            let group = DispatchGroup()
            for (source, destination, bufferSize) in lanes {
                group.enter()
                DispatchQueue.global().async {
                    copy(from: source, to: destination, bufferSize: bufferSize)
                    // Any lost direction retires the Host. Wake the remaining
                    // pumps before Virtualization can close their descriptors.
                    shutdown(control, SHUT_RDWR)
                    shutdown(STDIN_FILENO, SHUT_RDWR)
                    if let (local, guest) = bulk {
                        shutdown(local, SHUT_RDWR)
                        shutdown(guest, SHUT_RDWR)
                    }
                    group.leave()
                }
            }
            group.notify(queue: .global()) { continuation.resume() }
        }
    }

    private static func copy(from source: Int32, to destination: Int32, bufferSize: Int) {
        var buffer = [UInt8](repeating: 0, count: bufferSize)
        buffer.withUnsafeMutableBytes { bytes in
            guard let address = bytes.baseAddress else { return }
            while true {
                let count = read(source, address, bytes.count)
                if count < 0 && errno == EINTR { continue }
                if count <= 0 { return }
                var written = 0
                while written < count {
                    let result = write(destination, address.advanced(by: written), count - written)
                    if result < 0 && errno == EINTR { continue }
                    if result <= 0 { return }
                    written += result
                }
            }
        }
    }
}
