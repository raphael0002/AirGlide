#!/bin/sh
# AirGlide: make /dev/uinput available now, without a reboot. The udev rule grants access to
# the logged-in local user only; log out and back in if the companion still reports no access.
modprobe uinput 2>/dev/null || true
udevadm control --reload-rules 2>/dev/null || true
udevadm trigger --subsystem-match=misc --sysname-match=uinput 2>/dev/null || true
exit 0
