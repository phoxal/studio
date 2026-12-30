// Separate disposable guests may share a DHCP reservation only after the previous guest exits.
import Foundation
import Virtualization

@main
struct NetworkTests {
    @MainActor static func main() throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: false)
        defer { try? FileManager.default.removeItem(at: directory) }

        func reserve() throws -> (String, FileHandle) {
            let vm = VZVirtualMachineConfiguration()
            let lease = try Launcher.attachNetwork(to: vm, in: directory)
            precondition(vm.networkDevices.count == 1)
            let device = vm.networkDevices[0]
            precondition(device.attachment is VZNATNetworkDeviceAttachment)
            precondition(device.macAddress.isLocallyAdministeredAddress)
            precondition(device.macAddress.isUnicastAddress)
            return (device.macAddress.string, lease)
        }

        let (first, owner) = try reserve()
        let (other, second) = try reserve()
        precondition(first != other)
        try owner.close()
        for _ in 0..<300 {
            let (next, lease) = try reserve()
            precondition(next == first)
            try lease.close()
        }
        try second.close()
        print("Verified 300 successive guest network reservations alongside a separate concurrent guest.")
    }
}
