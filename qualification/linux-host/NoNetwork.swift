import Foundation
import Virtualization

@main
struct NoNetwork {
    @MainActor static func main() async throws {
        let args = CommandLine.arguments
        let disk = URL(fileURLWithPath: args[1])
        let efi = URL(fileURLWithPath: args[2])
        let log = URL(fileURLWithPath: args[3])
        let config = VZVirtualMachineConfiguration()
        config.platform = VZGenericPlatformConfiguration()
        config.cpuCount = 2
        config.memorySize = 2 << 30
        config.entropyDevices = [VZVirtioEntropyDeviceConfiguration()]
        config.networkDevices = []
        config.directorySharingDevices = []
        config.socketDevices = []
        let boot = VZEFIBootLoader()
        boot.variableStore = VZEFIVariableStore(url: efi)
        config.bootLoader = boot
        config.storageDevices = [
            VZVirtioBlockDeviceConfiguration(attachment: try VZDiskImageStorageDeviceAttachment(url: disk, readOnly: false))
        ]
        _ = FileManager.default.createFile(atPath: log.path, contents: nil)
        let serial = VZVirtioConsoleDeviceSerialPortConfiguration()
        serial.attachment = VZFileHandleSerialPortAttachment(
            fileHandleForReading: nil, fileHandleForWriting: try FileHandle(forWritingTo: log))
        config.serialPorts = [serial]
        try config.validate()
        print("network_devices=\(config.networkDevices.count) shared_directories=\(config.directorySharingDevices.count) vsock_devices=\(config.socketDevices.count)")
        let vm = VZVirtualMachine(configuration: config)
        let start = ContinuousClock.now
        try await vm.start()
        let until = start + .seconds(55)
        while vm.state == .running && ContinuousClock.now < until {
            try await Task.sleep(for: .milliseconds(50))
        }
        print("elapsed=\(start.duration(to: .now)) state=\(vm.state.rawValue)")
        if vm.state != .stopped {
            if vm.canStop { try await vm.stop() }
            exit(2)
        }
        let console = try String(contentsOf: log, encoding: .utf8)
        guard console.contains("PXVM_NO_NETWORK_OK") else { exit(3) }
        print("guest_poweroff=clean")
    }
}
