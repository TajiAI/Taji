"""Fails unless the tar on stdin, a .deb's files, holds only what package.sh lays, as it lays it. dpkg unpacks it as root, so a cron
job, a service, a setuid file, a device, or a link out of /opt/Taji would be root's to run.
  dpkg-deb --fsys-tarfile <deb> | python3 -I engine/crates/taji/scripts/deb_files.py window/linux/apparmor"""

import sys
import tarfile

PROFILE = "./etc/apparmor.d/taji-window"
FILES = (PROFILE, "./usr/share/applications/taji.desktop", "./usr/share/icons/hicolor/512x512/apps/taji.png")
LINK = ("./usr/bin/taji", "/opt/Taji/resources/bin/taji")


def fault(member):
    """What is wrong with one entry, or None."""
    if (member.uid, member.gid, member.uname, member.gname) != (0, 0, "root", "root"):
        return "is not root's"
    if member.issym():
        return None if (member.name, member.linkname) == LINK else f"is a link to {member.linkname}"
    if not (member.isfile() or member.isdir()):
        return "is no file, directory or symbolic link"
    if member.mode not in (0o755, 0o644):
        return f"has mode {member.mode:o}"
    if ".." in member.name.split("/"):
        return "climbs"
    if member.isfile() and not (member.name in FILES or member.name.startswith("./opt/Taji/")):
        return "is not one package.sh lays"
    return None


def faults(tar, profile):
    found, seen = [], set()
    for member in tar:
        why = "is there twice" if member.name in seen else fault(member)
        seen.add(member.name)
        if why is None and member.name == PROFILE and tar.extractfile(member).read() != profile:
            why = "is not the commit's"
        if why:
            found.append(f"{member.name} {why}")
    return found + [f"{name} is missing" for name in (*FILES, LINK[0]) if name not in seen]


if __name__ == "__main__":
    with open(sys.argv[1], "rb") as profile, tarfile.open(fileobj=sys.stdin.buffer, mode="r|") as files:
        wrong = faults(files, profile.read())
    for line in wrong:
        print(f"::error::{line}")
    sys.exit(bool(wrong))
