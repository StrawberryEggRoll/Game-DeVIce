"""Run at the project root with Python 3.11+ after windows/plugin.cmd."""
import hashlib
from pathlib import Path
import shutil
from zipfile import ZipFile, ZIP_DEFLATED

# The same selection works in a checkout and an extracted source release.
# Keep root files, generated art and test fixtures explicit. Never collect a
# whole working tree, a launcher's stream folder or local deployment helpers.
ROOT_FILES = {
    '.gitignore', 'build.rs', 'Cargo.lock', 'Cargo.toml', 'CHANGELOG.md',
    'icon.png', 'LICENSE', 'mod.toml', 'NOTICE.txt', 'README.md',
    'rust-toolchain.toml', 'SWAP-THE-PHONE.md', 'WINDOWS.md',
}
EXTRA_FILES = {
    'crates/pengvin-mod/Cargo.toml', 'crates/pengvin-mod/include/pengvin_mod.h',
    'src/art/body.txt', 'src/art/body.bin', 'src/art/lens.bin',
    'src/art/normal.bin', 'src/art/rough.bin', 'src/pk/hash.in',
    'tests/demo.gbc', 'tests/gba-clock.s',
    'windows/sdk/LICENSE', 'windows/sdk/game_ui.hpp', 'windows/sdk/vise.h',
    'windows/build.cmd', 'windows/plugin.cmd', 'windows/package.py',
    'windows/screen_mesh.py',
}
DEMO_SHA256 = 'd5419783b4128647830b8f5fa7d0ab4553e91bc6b4fbb55d9ebca6deb340c143'

# Only direct children of these directories are eligible.
SOURCE_DIRS = {
    'crates/pengvin-mod/src': {'.rs'},
    'crates/pengvin-mod/src/retained': {'.rs'},
    'docs': {'.jpg', '.jpeg', '.gif'},
    'src': {'.rs'},
    'src/access': {'.c', '.h'},
    'src/art': {'.py'},
    'src/pk': {'.rs'},
    'src/windows': {'.rs'},
    'tests': set(),
    'upstream': {'.c', '.h'},
    'windows': {'.cpp', '.hpp', '.c', '.h'},
    'windows/installer': {
        '.cs', '.csproj', '.cmd', '.manifest', '.ico', '.jpg', '.jpeg', '.png',
        '.ps1', '.md', '.py', '.resx', '.rc', '.props', '.targets',
    },
}

# Only the bundled cores have nested source trees. Keep their build files
# and notices, including the third-party licences referenced by UPSTREAM.md.
CORE_DIRS = (
    'upstream/vendor/binjgb', 'upstream/cores/gba', 'upstream/cores/nes',
    'upstream/cores/snes', 'upstream/cores/genesis',
)
CORE_TYPES = {'.c', '.h', '.s', '.py', '.inc', '.def', '.scm', '.coef', '.t'}
CORE_FILES = {
    'authors', 'copying', 'license', 'license.txt', 'licence.txt', 'source.txt',
    'changes.txt', 'nes_ntsc.txt', 'readme.txt', 'readme.md', 'todo.md', 'upstream.md',
    '.gitignore', '.gitmodules', 'cmakelists.txt', 'makefile', 'makefile.common',
    'makefile.libretro',
}
SKIP_DIRS = {
    '__pycache__', 'bin', 'build', 'debug', 'dist', 'local', 'obj', 'out',
    'release', 'roms', 'saves', 'states', 'stream', 'target', 'temp', 'tmp',
}
PRIVATE_PREFIXES = (
    '.', 'local', 'private', 'personal', 'secret', 'credential', 'password',
    'token', 'apikey', 'api-key', 'api_key',
)
GAME_TYPES = {
    '.gb', '.gbc', '.gba', '.nes', '.sfc', '.smc', '.gen', '.bin', '.rom',
    '.sav', '.state', '.rpf', '.zdr', '.ydr', '.ytd', '.ztd', '.xvd',
}


def collect(folder, extensions, recursive=False):
    if folder.resolve() != Path.cwd() / folder:
        raise ValueError(f"linked source directory: {folder}")
    for entry in folder.iterdir():
        lower = entry.name.lower()
        if lower.startswith(PRIVATE_PREFIXES) and lower not in CORE_FILES:
            continue
        if entry.is_dir():
            if recursive and lower not in SKIP_DIRS:
                yield from collect(entry, extensions, True)
            continue
        path = entry.as_posix()
        ext = entry.suffix.lower()
        if ext in GAME_TYPES and path not in EXTRA_FILES:
            raise ValueError(f"unexpected cartridge, save or game asset: {path}")
        notice = entry.parent.name == 'licenses' and ext == '.txt'
        if ext in extensions or (recursive and (lower in CORE_FILES or notice)):
            yield path


def source_paths():
    files = ROOT_FILES | EXTRA_FILES
    for folder, types in SOURCE_DIRS.items():
        files.update(collect(Path(folder), types))
    for folder in CORE_DIRS:
        files.update(collect(Path(folder), CORE_TYPES, True))
    for path in files:
        entry = Path(path)
        if not entry.is_file() or entry.resolve() != Path.cwd() / entry:
            raise ValueError(f"missing or linked source file: {path}")
        # Genesis cartridges can also use .md, reserved here for documentation.
        if entry.suffix.lower() == '.md' and '\0' in entry.read_text(encoding='utf-8'):
            raise ValueError(f"unexpected binary data in {path}")
    if hashlib.sha256(Path('tests/demo.gbc').read_bytes()).hexdigest() != DEMO_SHA256:
        raise ValueError("tests/demo.gbc is not the original homebrew fixture")
    required = {'src/windows.rs', 'windows/world.cpp'}
    required.update('windows/installer/' + name for name in (
        'ScreenMesh.cs', 'GameArchive.cs', 'GamePaths.cs', 'Cover.jpg', 'Installer.cs', 'Program.cs', 'build.cmd',
        'test.cmd', 'InstallerTests.cs', 'Setup.ico', 'setup.manifest'))
    if not required <= files:
        raise ValueError(f"missing project sources: {sorted(required - files)}")
    return sorted(files)


def main():
    paths = source_paths()
    name = 'Game-DeVIce-0.5.1-r11.1-VODKA-LMB'
    binary = Path('target/GameDevice.asi')
    digest = hashlib.sha256(binary.read_bytes()).hexdigest()
    dest = Path('dist')
    dest.mkdir(exist_ok=True)
    source = dest / (name + '-source.zip')
    package = dest / (name + '.zip')
    with ZipFile(source, 'w', ZIP_DEFLATED, compresslevel=7) as src:
        for f in paths:
            src.write(f, name + '/' + f)
    base = 'mods/GameDevice/'
    notices = {'license', 'licence', 'authors', 'upstream', 'copying'}
    with ZipFile(package, 'w', ZIP_DEFLATED, compresslevel=7) as mod:
        mod.write(binary, 'plugins/GameDevice.asi')
        mod.write('windows/screen_mesh.py', base + 'tools/screen_mesh.py')
        for folder in ['GB', 'GBC', 'GBA', 'NES', 'SNES', 'Genesis']:
            mod.mkdir(base + 'roms/' + folder + '/')
        for f in ['WINDOWS.md', 'NOTICE.txt', 'LICENSE']:
            mod.write(f, base + f)
        for f in paths:
            if f.startswith(('upstream/', 'windows/sdk/')) and Path(f).stem.lower() in notices:
                mod.write(f, base + 'licenses/' + f)
        mod.writestr(base + 'SHA256.txt', digest + '  plugins/GameDevice.asi\n')
    for archive in [source, package]:
        with ZipFile(archive) as z:
            assert z.testzip() is None
            if archive == package:
                assert z.read('plugins/GameDevice.asi') == binary.read_bytes()
                assert all(n.endswith('/') for n in z.namelist() if '/roms/' in n)
            else:
                assert all(z.read(name + '/' + p) == Path(p).read_bytes() for p in paths)
            print(archive, len(z.namelist()), 'entries', archive.stat().st_size, 'bytes')
    shutil.copyfile(binary, dest / binary.name)
    sums = ''.join(hashlib.sha256(p.read_bytes()).hexdigest() + '  ' + p.name + '\n'
                   for p in [dest / binary.name, package, source])
    (dest / 'SHA256SUMS.txt').write_text(sums, encoding='ascii')


if __name__ == '__main__':
    main()
