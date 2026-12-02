#!/bin/sh

SCRIPT_DIR="$(CDPATH='' cd "$(dirname "$0")" && pwd -P)"
LOG_FILE="${SCRIPT_DIR}/comically.log"
exec >"${LOG_FILE}" 2>&1
echo "=== comically starting $(date) ==="
STATE_FILE="${SCRIPT_DIR}/state.txt"
START_DIR="/mnt/us"
if [ -d "/mnt/us/comics" ]; then
    START_DIR="/mnt/us/comics"
fi

# copy binary off vfat/fuse so it is executable
if [ -f "${SCRIPT_DIR}/comically-reader" ]; then
    BIN_SRC="${SCRIPT_DIR}/comically-reader"
else
    BIN_SRC="${SCRIPT_DIR}/bin/comically-reader"
fi
cp -pf "${BIN_SRC}" /var/tmp/comically-reader
chmod 755 /var/tmp/comically-reader

STATUSBAR_STOPPED="no"
VOLUMD_STOPPED="no"
PILLOW_DISABLED="no"
AWESOME_STOPPED="no"

cleanup() {
    if [ "${STATUSBAR_STOPPED}" = "yes" ]; then
        start statusbar 2>/dev/null || true
    fi
    if [ "${VOLUMD_STOPPED}" = "yes" ]; then
        killall -CONT volumd 2>/dev/null || true
    fi
    if [ "${AWESOME_STOPPED}" = "yes" ]; then
        killall -CONT awesome 2>/dev/null || true
    fi
    lipc-set-prop com.lab126.blanket load screensaver 2>/dev/null || true
    if [ "${PILLOW_DISABLED}" = "yes" ]; then
        lipc-set-prop com.lab126.pillow disableEnablePillow enable 2>/dev/null || true
    fi
    # force kindle framework to repaint home cleanly over the framebuffer
    lipc-set-prop com.lab126.appmgrd start app://com.lab126.booklet.home 2>/dev/null || true
    rm -f /var/tmp/comically-reader
}
trap cleanup EXIT INT TERM

usleep 250000 2>/dev/null || sleep 1

# pillow draws the title bar and system dialogs over the framebuffer
if lipc-set-prop com.lab126.pillow disableEnablePillow disable 2>/dev/null; then
    PILLOW_DISABLED="yes"
fi

# freeze the window manager so the kual/home booklets can't repaint over us
if killall -STOP awesome 2>/dev/null; then
    AWESOME_STOPPED="yes"
fi

if [ -f /etc/upstart/statusbar.conf ]; then
    stop statusbar 2>/dev/null && STATUSBAR_STOPPED="yes"
fi

if killall -STOP volumd 2>/dev/null; then
    VOLUMD_STOPPED="yes"
fi

lipc-set-prop com.lab126.blanket unload screensaver 2>/dev/null || true

/var/tmp/comically-reader --dir "${START_DIR}" --state "${STATE_FILE}"
echo "=== comically exited with $? ==="
