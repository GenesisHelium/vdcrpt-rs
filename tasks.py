#
# Run `inv dist` to create an archive on the system you want to deploy for.
# Output will be placed in `dist/`.
#
# Format this file with `black` (`black tasks.py`).
#
# This isn't necessary for development builds. For that, use `cargo build`
# or `cargo run`.
#

from invoke import task  # pip install invoke
from pathlib import Path
import re
import shutil
import sys
from urllib.request import urlretrieve

TEMP = Path("temp")
DIST = Path("dist")
RESOURCES = Path("resources")

MANIFEST_FILE = Path("Cargo.toml")


def check_dir():
    if not MANIFEST_FILE.is_file():
        print("This script must be run from the root of the project.")
        sys.exit(1)


def get_version():
    try:
        text = MANIFEST_FILE.read_text(encoding="utf-8")
        match = re.search(r'^version\s*=\s*"(\d+)\.(\d+)\.(\d+)"', text, re.MULTILINE)
        major, minor, patch = match.groups()
        return f"{int(major):02}.{int(minor):02}.{int(patch):02}"
    except Exception:
        print("Warning: could not determine version", file=sys.stderr)
        return "unknown"


def guess_runtime():
    platform = sys.platform

    # TODO: arm64?

    if platform == "win32":
        return "win-x64"
    elif platform == "darwin":
        return "osx-x64"
    elif platform == "linux":
        return "linux-x64"
    else:
        raise NotImplementedError(f"Couldn't determine runtime for platform {platform}")


FFMPEG_BUILDS = {
    "win-x64": ("https://www.gyan.dev/ffmpeg/builds/ffmpeg-git-essentials.7z", "7z"),
    "osx-x64": ("https://evermeet.cx/ffmpeg/get", "7z"),
    "linux-x64": ("https://johnvansickle.com/ffmpeg/builds/ffmpeg-git-amd64-static.tar.xz", "tar.xz"),
}


def fetch_ffmpeg(c, runtime: str) -> Path:
    work_path = TEMP / runtime
    work_path.mkdir(parents=True, exist_ok=True)

    ffmpeg_path = work_path / "ffmpeg"
    if runtime == "win-x64":
        ffmpeg_path = ffmpeg_path.with_suffix(".exe")

    if ffmpeg_path.is_file():
        print("Reusing existing FFmpeg at", ffmpeg_path)
        return ffmpeg_path

    url, ext = FFMPEG_BUILDS[runtime]
    archive_name = f"ffmpeg-{runtime}.{ext}"

    with c.cd(work_path):  # only applies to c.run
        if not (work_path / archive_name).is_file():
            print_step(f"Downloading {archive_name} from {url}")
            urlretrieve(url, work_path / archive_name)

        if runtime == "win-x64":
            c.run(f"7z e {archive_name} ffmpeg.exe -r -y")

        elif runtime == "osx-x64":
            c.run(f"7z e {archive_name} ffmpeg -r -y")

        elif runtime == "linux-x64":
            c.run(
                f'tar --strip-components=1 -xvf {archive_name} --wildcards "*/ffmpeg"'
            )

        else:
            raise NotImplementedError(f"Unsupported runtime: {runtime}")

    assert ffmpeg_path.is_file(), "ffmpeg not extracted to expected path"
    return ffmpeg_path


@task
def clean(c):
    c.run("cargo clean")

    for script_path in (TEMP, DIST):
        shutil.rmtree(script_path, ignore_errors=True)
        script_path.mkdir(parents=True, exist_ok=True)


def print_step(msg):
    print()
    print(">>>", msg)
    print()


INFO_PLIST = """<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>vdcrpt</string>
    <key>CFBundleDisplayName</key><string>vdcrpt</string>
    <key>CFBundleIdentifier</key><string>me.branchpanic.vdcrpt</string>
    <key>CFBundleShortVersionString</key><string>{version}</string>
    <key>CFBundleVersion</key><string>{version}</string>
    <key>CFBundleExecutable</key><string>vdcrpt</string>
    <key>CFBundleIconFile</key><string>vdcrpt.icns</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>NSPrincipalClass</key><string>NSApplication</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
"""


@task
def dist(c, runtime=""):
    check_dir()

    host_runtime = guess_runtime()
    runtime = runtime or host_runtime
    version = get_version()

    if runtime != host_runtime:
        print(
            f"Cannot build for {runtime} on this host ({host_runtime}). "
            "Run this task on the platform you want to deploy for."
        )
        sys.exit(1)

    print(f"Building vdcrpt {version} release archive for {runtime}")

    dist_path = DIST / f"vdcrpt-{version}-{runtime}"
    shutil.rmtree(dist_path, ignore_errors=True)
    dist_path.mkdir(parents=True, exist_ok=True)

    print_step("Fetching FFmpeg")
    ffmpeg_path = fetch_ffmpeg(c, runtime)

    print_step(f"Building for {runtime}")
    c.run("cargo build --release --bin vdcrpt")

    binary_name = "vdcrpt.exe" if runtime == "win-x64" else "vdcrpt"
    binary_path = Path("target") / "release" / binary_name
    assert binary_path.is_file(), f"cargo did not produce {binary_path}"

    if runtime == "win-x64":
        shutil.copy(binary_path, dist_path / "vdcrpt.exe")
        shutil.copy(ffmpeg_path, dist_path / "ffmpeg.exe")

    elif runtime == "linux-x64":
        appdir_path = TEMP / "vdcrpt.AppDir"
        shutil.rmtree(appdir_path, ignore_errors=True)
        shutil.copytree(RESOURCES / "vdcrpt.AppDir", appdir_path)

        shutil.copy(binary_path, appdir_path / "vdcrpt")
        shutil.copy(ffmpeg_path, appdir_path / "ffmpeg")

        print_step("Creating AppImage")

        appimagetool = TEMP / "appimagetool-x86_64.AppImage"
        if not appimagetool.is_file():
            appimagetool_url = "https://github.com/AppImage/AppImageKit/releases/download/13/appimagetool-x86_64.AppImage"
            print("Downloading AppImage tool from", appimagetool_url)
            urlretrieve(appimagetool_url, appimagetool)
            c.run(f"chmod +x {appimagetool}")

        appimage_path = dist_path / f"vdcrpt-{version}-{runtime}.AppImage"
        c.run(f'ARCH=x86_64 "{appimagetool}" "{appdir_path}" "{appimage_path}"')
        c.run(f'chmod +x "{appimage_path}"')

    elif runtime == "osx-x64":
        bundle_path = dist_path / "vdcrpt.app"
        macos_path = bundle_path / "Contents/MacOS"
        resources_path = bundle_path / "Contents/Resources"
        macos_path.mkdir(parents=True, exist_ok=True)
        resources_path.mkdir(parents=True, exist_ok=True)

        (bundle_path / "Contents/Info.plist").write_text(
            INFO_PLIST.format(version=version), encoding="utf-8"
        )
        shutil.copy(binary_path, macos_path / "vdcrpt")
        shutil.copy(ffmpeg_path, macos_path / "ffmpeg")
        shutil.copy(RESOURCES / "vdcrpt.icns", resources_path / "vdcrpt.icns")

        print_step("Signing .app")

        c.run(f'codesign --remove-signature "{bundle_path}"')
        c.run(f'codesign --force --deep --sign - "{bundle_path}"')

    else:
        print(f"Unsupported runtime: {runtime}")
        sys.exit(1)

    print_step("Copying resources")
    shutil.copy("LICENSE", dist_path / "LICENSE.txt")
    shutil.copy("README_USER.md", dist_path / "README.txt")

    print_step("Creating archive")
    shutil.make_archive(dist_path, "zip", dist_path)

    print()
    print("Done! Archive created at", f"{dist_path}.zip")
