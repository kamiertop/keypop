"""Package the native build and smoke-test the extracted files without touching the desktop."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import tomllib
import zipfile


def run(*args, **kwargs):
    return subprocess.run(args, check=True, **kwargs)


def output(*args):
    return subprocess.check_output(args, text=True).strip()


def notices(host, folder):
    metadata = json.loads(output("cargo", "metadata", "--locked", "--format-version=1",
                                 "--filter-platform", host))
    lines = ["Rust dependencies (Cargo metadata)", ""]
    for pkg in metadata["packages"]:
        if pkg["id"] == metadata["resolve"]["root"]:
            continue
        name = f"{pkg['name']}-{pkg['version']}"
        source = Path(pkg["manifest_path"]).parent
        lines.append(f"{name}  {pkg['license'] or 'REVIEW'}")
        for path in sorted(source.iterdir()):
            if path.is_file() and path.name.upper().startswith(("LICENSE", "COPYING", "NOTICE")):
                dest = folder / "licenses" / name
                dest.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(path, dest / path.name)
    (folder / "THIRD-PARTY.txt").write_text("\n".join(lines) + "\n")


def smoke(archive, name, work, version, uuid):
    home = work / "test home"
    config = home / ".config/keypop/config.toml"
    config.parent.mkdir(parents=True)
    config.write_text("paused = true\n")
    env = dict(os.environ, HOME=str(home), XDG_CONFIG_HOME=str(home / ".config"), DBUS_SESSION_BUS_ADDRESS="")
    run("tar", "-xzf", archive, "-C", home)
    package = home / name
    install = package / "packaging/install.sh"
    desktop = home / ".local/share/applications/keypop.desktop"
    ext = home / ".local/share/gnome-shell/extensions" / uuid
    binary = home / ".local/bin/keypop-gui"
    icon = home / ".local/share/icons/hicolor/scalable/apps/keypop.svg"
    for _ in range(2):
        run(install, "--no-auth", env=env, stdin=subprocess.DEVNULL)
        run("desktop-file-validate", desktop)
        if output(binary, "--version") != f"Keypop {version}" or not icon.is_file():
            raise RuntimeError("安装版本或图标不正确")
        for file in (package / "extension").iterdir():
            if file.read_bytes() != (ext / file.name).read_bytes():
                raise RuntimeError(f"扩展不匹配 {file.name}")
    autostart = home / ".config/autostart/keypop.desktop"
    autostart.parent.mkdir(parents=True)
    autostart.write_text("test")
    run(package / "packaging/uninstall.sh", env=env)
    if any(p.exists() for p in (binary, desktop, icon, ext, autostart)) or config.read_text() != "paused = true\n":
        raise RuntimeError("卸载残留或配置被修改")


def main(host):
    version = tomllib.loads(Path("Cargo.toml").read_text())["package"]["version"]
    meta = json.loads(Path("extension/metadata.json").read_text())
    uuid = meta["uuid"]
    if uuid != "keypop@gmail.com":
        raise ValueError("请同步安装脚本和扩展 UUID")
    name = f"keypop-{version}-{host}"
    dest = Path("dist") / f"v{version}-{host}"
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        root = work / name
        (root / "bin").mkdir(parents=True)
        shutil.copy2(Path("target") / host / "release/keypop-gui", root / "bin")
        for path in ("README.md", "README.zh-CN.md", "CHANGELOG.md", "LICENSE", "fedora_gnome_rust_cpui.md",
                     "packaging/install.sh", "packaging/uninstall.sh", "assets/keypop.svg"):
            (root / path).parent.mkdir(exist_ok=True)
            shutil.copy2(path, root / path)
        for license_file in Path(".").glob("LICENSE*"):
            if license_file.is_file():
                shutil.copy2(license_file, root)
        ext = work / f"{uuid}-v{meta['version']}.shell-extension.zip"
        shutil.copyfile(f"target/{uuid}.shell-extension.zip", ext)
        with zipfile.ZipFile(ext) as archive:
            if set(archive.namelist()) != {"metadata.json", "extension.js", "prefs.js"}:
                raise ValueError("扩展文件不完整")
            archive.extractall(root / "extension")
        notices(host, root)
        info = [name, f"Extension {meta['version']}", output("rustc", "-V"), output("cargo", "-V"),
                output("getconf", "GNU_LIBC_VERSION"), Path("/etc/os-release").read_text()]
        (root / "BUILD.txt").write_text("\n".join(info))
        bundle = work / f"{name}.tar.gz"
        run("tar", "--sort=name", "--owner=0", "--group=0", "--mtime=@0",
            "-czf", bundle, "-C", work, name)
        smoke(bundle, name, work, version, uuid)
        dest.mkdir(parents=True, exist_ok=True)
        sums = []
        for artifact in (bundle, ext):
            shutil.copyfile(artifact, dest / artifact.name)
            sums.append(f"{hashlib.sha256(artifact.read_bytes()).hexdigest()}  {artifact.name}")
        (dest / "SHA256SUMS").write_text("\n".join(sums) + "\n")
        run("sha256sum", "-c", "SHA256SUMS", cwd=dest)
        print("已通过本地安装、升级与卸载检查", dest)


if __name__ == "__main__":
    main(sys.argv[1])
