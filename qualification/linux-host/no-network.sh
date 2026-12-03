#!/bin/bash
set -euo pipefail
exec >/dev/hvc0 2>&1
set -x
echo PXVM_NO_NETWORK_START
ip -br link show
test "$(ls -A /sys/class/net)" = lo
for id in /sys/bus/virtio/devices/*/device; do
    test "$(cat "$id")" != "0x0013"
done
! findmnt -t virtiofs,9p
test ! -e /opt/phoxal-lab-host-canaries/mac-file.txt
test ! -e /opt/phoxal-lab-host-canaries/mac-credential.txt
test ! -e /opt/pxvm-qual/other-only.txt
test -z "$(ip route show default)"
test "$(cat /opt/pxvm-qual/input.txt)" = "admitted camera calibration"
echo PXVM_NO_NETWORK_OK
systemctl --no-block poweroff
