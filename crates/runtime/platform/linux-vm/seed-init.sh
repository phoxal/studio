#!/bin/sh
set -eu

systemctl mask --runtime --now serial-getty@hvc0.service
log=/var/log/phoxal-seed.log
exec >"$log" 2>&1
trap 'status=$?; tail -c 10000 "$log" >/dev/hvc0; printf "PHOXAL_SEED_FAILED (%s)\n" "$status" >/dev/hvc0; systemctl poweroff --no-block' EXIT
export DEBIAN_FRONTEND=noninteractive
mkdir -p /run/phoxal-seed
mount -t iso9660 -o ro,nodev,nosuid /dev/disk/by-label/CIDATA /run/phoxal-seed
payload=/run/phoxal-seed/kit
for unit in "$payload"/systemd/*; do
    name=${unit##*/}
    case "$name" in
        *.template) name="${name%.template}@.service" ;;
    esac
    install -m644 "$unit" "/etc/systemd/system/$name"
done
install -m644 "$payload"/udev/*.rules /etc/udev/rules.d/
install -m644 "$payload"/network/*.network /etc/systemd/network/
install -D -m755 "$payload/phoxal-provision" /usr/local/libexec/phoxal-provision
sed -i 's#http://ports.ubuntu.com/ubuntu-ports#https://ports.ubuntu.com/ubuntu-ports#g' /etc/apt/sources.list.d/ubuntu.sources

if [ -f "$payload/phoxal-build" ]; then
    install -D -m755 "$payload/phoxal-build" /usr/local/libexec/phoxal-build
    apt() {
        apt-get -q -o Dpkg::Use-Pty=0 -o Acquire::ForceIPv4=true \
            -o Acquire::Languages=none -o Acquire::Retries=2 -o Acquire::https::Timeout=20 "$@"
    }
    printf 'Installing Ubuntu build tools\n' >/dev/hvc0
    apt -o APT::Update::Error-Mode=any update
    # A provider alone satisfies APT but cannot supply a receipt for the named package.
    apt -o DPkg::Lock::Timeout=45 --yes --no-install-recommends install build-essential curl pkgconf pkg-config
    printf 'Installing the pinned Linux Rust toolchain\n' >/dev/hvc0
    scratch=$(mktemp -d)
    cd "$scratch"
    rustup_url=https://static.rust-lang.org/rustup/dist/aarch64-unknown-linux-gnu/rustup-init
    curl --fail --silent --show-error --location --proto '=https' --proto-redir '=https' "$rustup_url" -o rustup-init
    curl --fail --silent --show-error --location --proto '=https' --proto-redir '=https' "$rustup_url.sha256" -o rustup-init.sha256
    sha256sum -c rustup-init.sha256
    chmod 755 rustup-init
    release=$(cat "$payload/toolchain")
    RUSTUP_HOME="$scratch/rustup" CARGO_HOME="$scratch/cargo" RUSTUP_INIT_SKIP_PATH_CHECK=yes \
        ./rustup-init -y --profile minimal --default-toolchain "$release" --no-modify-path
    mv "$scratch/rustup/toolchains/$release-aarch64-unknown-linux-gnu" /opt/phoxal-rust
    /opt/phoxal-rust/bin/rustc --version
    cd /
    rm -rf "$scratch"
else
    systemctl enable phoxal-host.socket
fi

systemctl mask ssh.socket ssh.service
systemd-analyze verify --man=no /etc/systemd/system/phoxal-*.socket
touch /etc/cloud/cloud-init.disabled
sync
printf 'PHOXAL_SEED_READY\n' >/dev/hvc0
trap - EXIT
systemctl poweroff --no-block
