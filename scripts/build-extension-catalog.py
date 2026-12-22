#!/usr/bin/env python3
"""Package Nova extensions as .novaext release assets and generate the GitHub Pages catalog."""

from __future__ import annotations

import argparse
import hashlib
import html
import json
import os
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import zipfile
from datetime import datetime, timezone
from pathlib import Path, PurePosixPath

ROOT = Path(__file__).resolve().parent.parent
DEFAULT_CONFIG = ROOT / "extension-catalog" / "catalog.json"
DEFAULT_EXAMPLES = ROOT / "examples" / "extensions"
DEFAULT_COMMUNITY = ROOT / "community-extensions"
TEMPLATE_DIR = ROOT / "extension-catalog" / "site"

MEDIA_TYPES = {".png": "image/png", ".svg": "image/svg+xml"}
MAX_MEDIA_BYTES = 3 * 1024 * 1024
MAX_MEDIA_ITEMS = 8
EXCLUDED_PARTS = {".git", "target", "__pycache__", ".DS_Store", "Thumbs.db"}
EXCLUDED_SUFFIXES = {".pyc", ".pyo"}
ID_RE = re.compile(r"^[a-z0-9][a-z0-9._-]*$")
VERSION_RE = re.compile(r"^[0-9A-Za-z._-]+$")
ASSET_RE = re.compile(r"^[0-9A-Za-z._-]+$")
FIXED_ZIP_TIME = (2020, 1, 1, 0, 0, 0)
SIGNATURE_FILE = "extension.sig"
SIGNATURE_DIGEST_PREFIX = b"nova-extension-package-v1\0"
PRIVATE_KEY_PREFIX = "nova-ed25519-pkcs8:"
ED25519_SPKI_PREFIX = bytes.fromhex("302a300506032b6570032100")
SIGNING_KEY_ENV = "NOVA_EXTENSION_SIGNING_KEY"


class BuildError(Exception):
    pass


def fail(message: str) -> None:
    raise BuildError(message)


def read_json(path: Path) -> dict:
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except FileNotFoundError:
        fail(f"missing required file: {path}")
    except json.JSONDecodeError as error:
        fail(f"invalid JSON in {path}: {error}")
    if not isinstance(data, dict):
        fail(f"{path} must contain a JSON object")
    return data


def clean_text(value: object) -> str:
    return str(value).strip() if value is not None else ""


def unique_strings(values: list[object]) -> list[str]:
    seen: set[str] = set()
    result: list[str] = []
    for value in values:
        text = clean_text(value)
        if not text:
            continue
        key = text.lower()
        if key in seen:
            continue
        seen.add(key)
        result.append(text)
    return result


def resolve_inside(base: Path, relative: str) -> Path | None:
    text = clean_text(relative).replace("\\", "/")
    if not text or text.startswith("/") or ":" in text:
        return None
    parts = PurePosixPath(text).parts
    if any(part in ("..", "") for part in parts):
        return None
    base_resolved = base.resolve()
    candidate = (base_resolved / Path(*parts)).resolve()
    try:
        candidate.relative_to(base_resolved)
    except ValueError:
        return None
    return candidate


def parse_manifest(package_dir: Path) -> dict:
    manifest_path = package_dir / "extension.json"
    if not manifest_path.is_file():
        fail(f"{package_dir.name}: no extension.json found")
    raw = read_json(manifest_path)

    name = clean_text(raw.get("name"))
    if not name:
        fail(f"{package_dir.name}: manifest is missing 'name'")
    publisher = clean_text(raw.get("publisher")) or "local"
    version = clean_text(raw.get("version")) or "0.1.0"
    ext_id = f"{publisher}.{name}".lower()
    if len(ext_id) > 120 or not ID_RE.match(ext_id) or "." not in ext_id or ".." in ext_id:
        fail(f"{package_dir.name}: invalid extension id '{ext_id}'")
    if len(version) > 64 or not VERSION_RE.match(version):
        fail(f"{package_dir.name}: invalid version '{version}'")

    raw_api = raw.get("apiVersion")
    try:
        min_api = int(raw_api) if raw_api is not None else 2
    except (TypeError, ValueError):
        fail(f"{package_dir.name}: invalid apiVersion '{raw_api}'")
    if min_api not in (1, 2):
        fail(f"{package_dir.name}: apiVersion must be 1 or 2")

    categories = unique_strings(raw.get("categories", []) if isinstance(raw.get("categories"), list) else [])
    keywords = unique_strings(raw.get("keywords", []) if isinstance(raw.get("keywords"), list) else [])
    screenshots = [
        clean_text(item)
        for item in (raw.get("screenshots", []) if isinstance(raw.get("screenshots"), list) else [])
        if clean_text(item)
    ]
    contributes = raw.get("contributes") if isinstance(raw.get("contributes"), dict) else {}
    raw_languages = contributes.get("languages") if isinstance(contributes.get("languages"), list) else []
    languages: list[dict] = []
    seen_language_ids: set[str] = set()
    for item in raw_languages:
        if not isinstance(item, dict):
            continue
        language_id = clean_text(item.get("id")).lower()
        if not language_id or len(language_id) > 64 or language_id in seen_language_ids:
            continue
        language_extensions = []
        for candidate in item.get("extensions", []) if isinstance(item.get("extensions"), list) else []:
            normalized = clean_text(candidate).lower().lstrip(".")
            if normalized and len(normalized) <= 24 and normalized not in language_extensions:
                language_extensions.append(normalized)
        filenames = unique_strings(
            item.get("filenames", []) if isinstance(item.get("filenames"), list) else []
        )
        if not language_extensions and not filenames:
            continue
        seen_language_ids.add(language_id)
        languages.append(
            {
                "id": language_id,
                "label": clean_text(item.get("label"))[:64] or language_id,
                "extensions": language_extensions[:32],
                "filenames": filenames[:32],
            }
        )
        if len(languages) >= 64:
            break
    return {
        "id": ext_id,
        "publisher": publisher.lower(),
        "name": name.lower(),
        "display_name": clean_text(raw.get("displayName")) or name,
        "description": clean_text(raw.get("description")),
        "version": version,
        "categories": categories,
        "keywords": keywords,
        "icon": clean_text(raw.get("icon")),
        "screenshots": screenshots,
        "languages": languages,
        "min_api_version": min_api,
        "folder": package_dir.name,
    }


def validate_media_file(path: Path, label: str) -> None:
    suffix = path.suffix.lower()
    if suffix not in MEDIA_TYPES:
        fail(f"{label}: unsupported image type '{suffix}' (use PNG or SVG)")
    size = path.stat().st_size
    if size == 0:
        fail(f"{label}: image file is empty")
    if size > MAX_MEDIA_BYTES:
        fail(f"{label}: image is {size} bytes (limit {MAX_MEDIA_BYTES})")
    head = path.read_bytes()[:512]
    if suffix == ".png" and not head.startswith(b"\x89PNG\r\n\x1a\n"):
        fail(f"{label}: file does not have a PNG signature")
    if suffix == ".svg" and b"<svg" not in head.lower():
        fail(f"{label}: file does not look like SVG")


def manifest_media_path(package_dir: Path, relative: str, label: str) -> Path:
    candidate = resolve_inside(package_dir, relative)
    if candidate is None:
        fail(f"{label}: path '{relative}' escapes the package directory")
    if not candidate.is_file():
        fail(f"{label}: declared file '{relative}' does not exist")
    validate_media_file(candidate, label)
    return candidate


def override_media_path(relative: str, label: str) -> Path:
    candidate = resolve_inside(ROOT, relative)
    if candidate is None:
        fail(f"{label}: path '{relative}' must stay inside the repository")
    if not candidate.is_file():
        fail(f"{label}: override file '{relative}' does not exist")
    validate_media_file(candidate, label)
    return candidate


def collect_media(package_dir: Path, manifest: dict, override: dict) -> tuple[Path | None, list[Path]]:
    ext_id = manifest["id"]
    asset_dir = ROOT / "extension-catalog" / "assets" / manifest["folder"]

    icon_path: Path | None = None
    if "icon" in override and clean_text(override.get("icon")):
        icon_path = override_media_path(override["icon"], f"{ext_id} icon")
    elif manifest["icon"]:
        icon_path = manifest_media_path(package_dir, manifest["icon"], f"{ext_id} icon")
    else:
        for name in ("icon.svg", "icon.png"):
            candidate = asset_dir / name
            if candidate.is_file():
                validate_media_file(candidate, f"{ext_id} icon")
                icon_path = candidate
                break

    screenshots: list[Path] = []
    if "screenshots" in override:
        entries = override.get("screenshots")
        if not isinstance(entries, list):
            fail(f"{ext_id}: screenshots override must be a list")
        for index, entry in enumerate(entries):
            screenshots.append(override_media_path(entry, f"{ext_id} screenshot {index + 1}"))
    elif manifest["screenshots"]:
        for index, entry in enumerate(manifest["screenshots"]):
            screenshots.append(
                manifest_media_path(package_dir, entry, f"{ext_id} screenshot {index + 1}")
            )
    elif asset_dir.is_dir():
        for candidate in sorted(asset_dir.glob("screenshot*")):
            if candidate.is_file() and candidate.suffix.lower() in MEDIA_TYPES:
                validate_media_file(candidate, f"{ext_id} screenshot")
                screenshots.append(candidate)
    if len(screenshots) > MAX_MEDIA_ITEMS:
        fail(f"{ext_id}: at most {MAX_MEDIA_ITEMS} screenshots are supported")
    return icon_path, screenshots


def run_openssl(arguments: list[str]) -> subprocess.CompletedProcess[bytes]:
    try:
        return subprocess.run(
            ["openssl", *arguments],
            capture_output=True,
            check=False,
        )
    except FileNotFoundError:
        fail("OpenSSL is required for Nova extension package signing")


class SigningIdentity:
    def __init__(self, key_text: str) -> None:
        text = key_text.strip()
        if not text.startswith(PRIVATE_KEY_PREFIX):
            fail(f"signing key must start with '{PRIVATE_KEY_PREFIX}'")
        try:
            der = bytes.fromhex(text[len(PRIVATE_KEY_PREFIX):].strip())
        except ValueError:
            fail("signing key payload is not valid hex")
        self._tempdir = tempfile.TemporaryDirectory(prefix="nova-extension-signing-")
        self._root = Path(self._tempdir.name)
        self._key_path = self._root / "key.der"
        self._key_path.write_bytes(der)
        result = run_openssl(
            [
                "pkey",
                "-inform",
                "DER",
                "-in",
                str(self._key_path),
                "-pubout",
                "-outform",
                "DER",
            ]
        )
        if result.returncode != 0:
            fail(f"invalid signing key: {result.stderr.decode('utf-8', 'replace').strip()}")
        if len(result.stdout) < 32:
            fail("signing key did not yield an Ed25519 public key")
        self.public_key_hex = result.stdout[-32:].hex()
        self.key_id = hashlib.sha256(bytes.fromhex(self.public_key_hex)).hexdigest()[:16]
        self._message_path = self._root / "digest.bin"
        self._signature_path = self._root / "signature.bin"

    def signature_file_for_digest(self, digest: str) -> bytes:
        self._message_path.write_bytes(digest.encode("ascii"))
        result = run_openssl(
            [
                "pkeyutl",
                "-sign",
                "-inkey",
                str(self._key_path),
                "-keyform",
                "DER",
                "-rawin",
                "-in",
                str(self._message_path),
                "-out",
                str(self._signature_path),
            ]
        )
        if result.returncode != 0:
            fail(
                "signing failed: "
                + result.stderr.decode("utf-8", "replace").strip()
            )
        signature = self._signature_path.read_bytes()
        if len(signature) != 64:
            fail("signing produced an unexpected Ed25519 signature length")
        metadata = {
            "algorithm": "ed25519",
            "key_id": self.key_id,
            "public_key": self.public_key_hex,
            "signature": signature.hex(),
        }
        return json.dumps(metadata, indent=2).encode("utf-8")

    def close(self) -> None:
        self._tempdir.cleanup()


def digest_for_package_files(files: list[tuple[str, bytes]]) -> str:
    hasher = hashlib.sha256()
    hasher.update(SIGNATURE_DIGEST_PREFIX)
    for relative, data in sorted(files, key=lambda item: item[0]):
        relative_bytes = relative.encode("utf-8")
        hasher.update(struct.pack("<Q", len(relative_bytes)))
        hasher.update(relative_bytes)
        hasher.update(struct.pack("<Q", len(data)))
        hasher.update(data)
    return hasher.hexdigest()


def parse_signature_metadata(data: bytes, label: str) -> tuple[str, str, str]:
    try:
        metadata = json.loads(data.decode("utf-8"))
    except (UnicodeDecodeError, json.JSONDecodeError) as error:
        fail(f"{label}: malformed {SIGNATURE_FILE}: {error}")
    if not isinstance(metadata, dict):
        fail(f"{label}: {SIGNATURE_FILE} must contain a JSON object")
    algorithm = clean_text(metadata.get("algorithm"))
    if algorithm != "ed25519":
        fail(f"{label}: unsupported signature algorithm '{algorithm}'")
    key_id = clean_text(metadata.get("key_id")).lower()
    public_key = clean_text(metadata.get("public_key")).lower()
    signature = clean_text(metadata.get("signature")).lower()
    try:
        public_bytes = bytes.fromhex(public_key)
        signature_bytes = bytes.fromhex(signature)
    except ValueError:
        fail(f"{label}: signature public key or signature is not hex")
    if len(public_bytes) != 32 or len(signature_bytes) != 64:
        fail(f"{label}: unexpected signature key or signature length")
    computed_key_id = hashlib.sha256(public_bytes).hexdigest()[:16]
    if computed_key_id != key_id:
        fail(f"{label}: signature key id does not match its public key")
    return key_id, public_key, signature


def verify_digest_signature(label: str, public_key_hex: str, digest: str, signature_hex: str) -> None:
    with tempfile.TemporaryDirectory(prefix="nova-extension-verify-") as directory:
        root = Path(directory)
        public_path = root / "public.der"
        public_path.write_bytes(ED25519_SPKI_PREFIX + bytes.fromhex(public_key_hex))
        message_path = root / "digest.bin"
        message_path.write_bytes(digest.encode("ascii"))
        signature_path = root / "signature.bin"
        signature_path.write_bytes(bytes.fromhex(signature_hex))
        result = run_openssl(
            [
                "pkeyutl",
                "-verify",
                "-pubin",
                "-inkey",
                str(public_path),
                "-keyform",
                "DER",
                "-rawin",
                "-in",
                str(message_path),
                "-sigfile",
                str(signature_path),
            ]
        )
        if result.returncode != 0:
            fail(f"{label}: package contents do not match the signed digest")


def collect_package_files(package_dir: Path) -> list[tuple[str, bytes]]:
    entries: list[tuple[str, Path]] = []
    for path in package_dir.rglob("*"):
        if path.is_symlink() or not path.is_file():
            continue
        relative = path.relative_to(package_dir)
        if any(part in EXCLUDED_PARTS for part in relative.parts):
            continue
        if path.suffix.lower() in EXCLUDED_SUFFIXES:
            continue
        normalized = PurePosixPath(*relative.parts).as_posix()
        if normalized == SIGNATURE_FILE:
            continue
        entries.append((normalized, path))
    entries.sort(key=lambda item: item[0])
    if not entries:
        fail(f"{package_dir.name}: package directory is empty")
    if not any(relative == "extension.json" for relative, _ in entries):
        fail(f"{package_dir.name}: package root has no extension.json")
    private_key_marker = PRIVATE_KEY_PREFIX.encode("ascii")
    collected: list[tuple[str, bytes]] = []
    for relative, path in entries:
        data = path.read_bytes()
        if private_key_marker in data:
            fail(
                f"{package_dir.name}: file '{relative}' contains a private signing key; "
                "remove private keys before packaging"
            )
        collected.append((relative, data))
    return collected


def build_novaext(
    package_dir: Path,
    destination: Path,
    identity: SigningIdentity | None = None,
    allow_unsigned: bool = False,
    require_signature: bool = False,
) -> dict:
    files = collect_package_files(package_dir)
    signature_bytes: bytes | None = None
    if identity is not None:
        signature_bytes = identity.signature_file_for_digest(digest_for_package_files(files))
    else:
        existing_path = package_dir / SIGNATURE_FILE
        if not existing_path.is_file():
            if require_signature:
                fail(
                    f"{package_dir.name}: package has no {SIGNATURE_FILE}; "
                    "sign the package with 'Nova extension sign' before publishing"
                )
            if not allow_unsigned:
                fail(
                    f"{package_dir.name}: package has no {SIGNATURE_FILE}; "
                    f"pass --signing-key or {SIGNING_KEY_ENV}, or --allow-unsigned"
                )
        else:
            existing = existing_path.read_bytes()
            key_id, public_key, signature = parse_signature_metadata(existing, package_dir.name)
            digest = digest_for_package_files(files)
            verify_digest_signature(package_dir.name, public_key, digest, signature)
            if key_id != hashlib.sha256(bytes.fromhex(public_key)).hexdigest()[:16]:
                fail(f"{package_dir.name}: signature key id mismatch")
            signature_bytes = existing
    if signature_bytes is not None:
        files = [*files, (SIGNATURE_FILE, signature_bytes)]
        files.sort(key=lambda item: item[0])

    destination.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(destination, "w") as archive:
        for relative, data in files:
            info = zipfile.ZipInfo(
                relative,
                date_time=FIXED_ZIP_TIME,
            )
            info.compress_type = zipfile.ZIP_DEFLATED
            info.create_system = 3
            info.external_attr = (0o644 & 0xFFFF) << 16
            archive.writestr(info, data, compress_type=zipfile.ZIP_DEFLATED, compresslevel=9)
    return {
        "signed": signature_bytes is not None,
        "key_id": parse_signature_metadata(signature_bytes, package_dir.name)[0]
        if signature_bytes is not None
        else "",
    }


def verify_novaext(
    path: Path,
    label: str,
    require_signature: bool = False,
    expected_public_key: str | None = None,
) -> dict:
    try:
        with zipfile.ZipFile(path) as archive:
            names = archive.namelist()
            bad = archive.testzip()
    except zipfile.BadZipFile as error:
        fail(f"{label}: generated archive is invalid: {error}")
    if bad is not None:
        fail(f"{label}: generated archive failed CRC check on '{bad}'")
    if not names:
        fail(f"{label}: generated archive is empty")
    for name in names:
        if "\\" in name or name.startswith("/") or ":" in name:
            fail(f"{label}: generated archive entry '{name}' is unsafe")
        parts = PurePosixPath(name).parts
        if ".." in parts or "." in parts:
            fail(f"{label}: generated archive entry '{name}' is unsafe")
    if "extension.json" not in names:
        fail(f"{label}: generated archive is missing extension.json at the package root")

    files: list[tuple[str, bytes]] = []
    signature_data: bytes | None = None
    with zipfile.ZipFile(path) as archive:
        for info in archive.infolist():
            if info.is_dir():
                continue
            data = archive.read(info)
            if info.filename == SIGNATURE_FILE:
                signature_data = data
            else:
                files.append((info.filename, data))
    if signature_data is None:
        if require_signature:
            fail(f"{label}: generated archive is missing {SIGNATURE_FILE}")
        return {"signed": False, "key_id": ""}
    key_id, public_key, signature = parse_signature_metadata(signature_data, f"{label} archive")
    if expected_public_key is not None and public_key != expected_public_key.lower():
        fail(f"{label}: archive was not signed by the expected key")
    verify_digest_signature(f"{label} archive", public_key, digest_for_package_files(files), signature)
    return {"signed": True, "key_id": key_id}


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def reset_output_dir(path: Path, label: str) -> Path:
    resolved = path.resolve()
    protected = {
        ROOT,
        ROOT / "extension-catalog",
        ROOT / "examples",
        ROOT / "community-extensions",
        ROOT / "src",
        ROOT / ".git",
    }
    if resolved in protected or resolved in ROOT.parents or resolved == Path(resolved.anchor):
        fail(f"refusing to replace protected {label} directory: {resolved}")
    if resolved.exists():
        if not resolved.is_dir():
            fail(f"{label} output path is not a directory: {resolved}")
        shutil.rmtree(resolved)
    resolved.mkdir(parents=True, exist_ok=True)
    return resolved


def format_count(value: int) -> str:
    return f"{value:,}"


def render_card(entry: dict, site_prefix: str = "extensions/") -> str:
    icon_html = (
        f'<img class="icon" src="{html.escape(site_prefix + entry["icon"])}" alt="" loading="lazy">'
        if entry["icon"]
        else f'<div class="icon icon-fallback">{html.escape(entry["displayName"][:1].upper())}</div>'
    )
    shot_html = ""
    if entry["screenshots"]:
        shot = site_prefix + entry["screenshots"][0]
        shot_html = (
            f'<div class="shot"><img src="{html.escape(shot)}" '
            f'alt="{html.escape(entry["displayName"])} screenshot" loading="lazy"></div>'
        )
    badges = []
    if entry.get("community"):
        badges.append('<span class="badge community">Community</span>')
    elif entry["verified"]:
        badges.append('<span class="badge verified">Nova verified</span>')
    if entry["featured"]:
        badges.append('<span class="badge featured">Featured</span>')
    if entry.get("signed"):
        badges.append('<span class="badge">Signed</span>')
    badges.append(f'<span class="badge">v{html.escape(entry["version"])}</span>')
    chips = "".join(
        f'<span class="chip">{html.escape(category)}</span>'
        for category in entry["categories"][:8]
    )
    rating = ""
    if entry["rating"] > 0:
        rating = f' &middot; &#9733; {entry["rating"]:.1f}'
        if entry["ratingCount"] > 0:
            rating += f' ({format_count(entry["ratingCount"])})'
    publisher = "Nova" if entry["verified"] else entry["publisher"]
    downloads_label = f'{format_count(entry["downloads"])} download' + (
        "" if entry["downloads"] == 1 else "s"
    )
    return f"""<article class="card" id="{html.escape(entry['id'])}">
  {shot_html}
  <div class="card-body">
    <div class="card-head">
      {icon_html}
      <div>
        <h3 class="card-title">{html.escape(entry['displayName'])}</h3>
        <p class="meta">{html.escape(publisher)} &middot; {html.escape(entry['id'])}</p>
        <div class="badges">{''.join(badges)}</div>
      </div>
    </div>
    <p class="desc">{html.escape(entry['description'])}</p>
    <div class="chips">{chips}</div>
    <div class="card-foot">
      <span class="metrics"><span data-download-tag="{html.escape(entry['releaseTag'])}" data-download-asset="{html.escape(entry['asset'])}">{downloads_label}</span>{rating}</span>
      <span class="card-actions">
        <a class="primary" href="{html.escape(entry['downloadUrl'])}">Download .novaext</a>
        <a class="secondary" href="https://github.com/{html.escape(entry['_repository'])}/releases/tag/{html.escape(entry['releaseTag'])}">Release</a>
      </span>
    </div>
  </div>
</article>"""


def resolve_signing_key_text(key_path: Path | None) -> str | None:
    if key_path is not None:
        try:
            return key_path.read_text(encoding="utf-8")
        except OSError as error:
            fail(f"could not read signing key file {key_path}: {error}")
    env_value = os.environ.get(SIGNING_KEY_ENV, "")
    return env_value if env_value.strip() else None


def build(
    config_path: Path,
    examples_dir: Path,
    out_site: Path,
    out_releases: Path,
    signing_key: str | None = None,
    require_signature: bool = False,
    allow_unsigned: bool = False,
    community_dir: Path | None = None,
) -> dict:
    if require_signature and allow_unsigned:
        fail("--require-signature and --allow-unsigned cannot be combined")
    if require_signature and not (signing_key and signing_key.strip()):
        fail(
            f"--require-signature needs --signing-key or the {SIGNING_KEY_ENV} environment variable"
        )
    identity = SigningIdentity(signing_key) if signing_key and signing_key.strip() else None
    try:
        return build_with_identity(
            config_path,
            examples_dir,
            out_site,
            out_releases,
            identity,
            require_signature,
            allow_unsigned,
            community_dir,
        )
    finally:
        if identity is not None:
            identity.close()


def build_with_identity(
    config_path: Path,
    examples_dir: Path,
    out_site: Path,
    out_releases: Path,
    identity: SigningIdentity | None,
    require_signature: bool,
    allow_unsigned: bool,
    community_dir: Path | None = None,
) -> dict:
    config = read_json(config_path)
    repository = clean_text(config.get("repository"))
    release_tag = clean_text(config.get("releaseTag")) or "extensions-v1"
    catalog_name = clean_text(config.get("name")) or "Nova Extensions"
    site_title = clean_text(config.get("siteTitle")) or catalog_name
    site_description = clean_text(config.get("siteDescription")) or (
        "Extensions for the Nova code editor."
    )
    catalog_url = clean_text(config.get("catalogUrl")) or (
        f"https://gmosnm.github.io/{repository.split('/')[-1]}/extensions/index.json"
    )
    if len(repository.split("/")) != 2 or not all(
        re.match(r"^[A-Za-z0-9._-]+$", part) for part in repository.split("/")
    ):
        fail(f"invalid repository '{repository}' (expected owner/name)")
    if not ASSET_RE.match(release_tag) or ".." in release_tag:
        fail(f"invalid releaseTag '{release_tag}'")
    overrides = config.get("extensions", {})
    if not isinstance(overrides, dict):
        fail("catalog.json 'extensions' must be an object")

    if not examples_dir.is_dir():
        fail(f"examples directory not found: {examples_dir}")
    official_package_dirs = sorted(
        path
        for path in examples_dir.iterdir()
        if path.is_dir() and (path / "extension.json").is_file()
    )
    if not official_package_dirs:
        fail(f"no extension packages found in {examples_dir}")
    community_package_dirs: list[Path] = []
    if community_dir is not None:
        if community_dir.exists() and not community_dir.is_dir():
            fail(f"community extensions path is not a directory: {community_dir}")
        if community_dir.is_dir():
            community_package_dirs = sorted(
                path
                for path in community_dir.iterdir()
                if path.is_dir() and (path / "extension.json").is_file()
            )
    package_entries = [
        (path, False) for path in official_package_dirs
    ] + [
        (path, True) for path in community_package_dirs
    ]

    out_site = reset_output_dir(out_site, "site")
    out_releases = reset_output_dir(out_releases, "releases")
    icons_dir = out_site / "extensions" / "icons"
    screenshots_dir = out_site / "extensions" / "screenshots"
    icons_dir.mkdir(parents=True, exist_ok=True)
    screenshots_dir.mkdir(parents=True, exist_ok=True)

    epoch = os.environ.get("SOURCE_DATE_EPOCH")
    if epoch:
        try:
            timestamp = datetime.fromtimestamp(int(epoch), timezone.utc)
        except ValueError:
            fail(f"invalid SOURCE_DATE_EPOCH: {epoch}")
    else:
        timestamp = datetime.now(timezone.utc)
    updated = timestamp.strftime("%Y-%m-%dT%H:%M:%SZ")

    entries: list[dict] = []
    seen_ids: set[str] = set()
    checksum_lines: list[str] = []

    for package_dir, is_community in package_entries:
        manifest = parse_manifest(package_dir)
        ext_id = manifest["id"]
        if is_community and manifest["publisher"] == "nova":
            fail(f"community extension '{ext_id}' cannot use the reserved 'nova' publisher")
        if ext_id in seen_ids:
            fail(f"duplicate extension id '{ext_id}' ({package_dir.name})")
        seen_ids.add(ext_id)
        override = overrides.get(ext_id, {})
        if not isinstance(override, dict):
            fail(f"catalog override for '{ext_id}' must be an object")
        if is_community and bool(override.get("verified", False)):
            fail(f"community extension '{ext_id}' cannot be marked verified")
        if is_community and bool(override.get("featured", False)):
            fail(f"community extension '{ext_id}' cannot be marked featured")

        display_name = clean_text(override.get("displayName")) or manifest["display_name"]
        description = clean_text(override.get("description")) or manifest["description"]
        categories = unique_strings(
            override.get("categories", manifest["categories"])
            if isinstance(override.get("categories", manifest["categories"]), list)
            else []
        )
        tags = unique_strings(
            override.get("tags", manifest["keywords"])
            if isinstance(override.get("tags", manifest["keywords"]), list)
            else []
        )
        combined = unique_strings(categories + tags)
        categories = categories[:8]
        tags = [tag for tag in tags if tag not in categories]
        tags = [tag for tag in tags if tag.lower() not in {c.lower() for c in categories}]
        # The catalog viewer merges categories and tags; keep the visible result within 8 chips.
        visible = combined[:8]
        categories_out = [item for item in visible if item in categories]
        tags_out = [item for item in visible if item in tags]
        if not categories_out and visible:
            categories_out = visible[:1]
            tags_out = visible[1:]

        min_api_override = override.get("minApiVersion")
        try:
            min_api = int(min_api_override) if min_api_override is not None else manifest["min_api_version"]
        except (TypeError, ValueError):
            fail(f"{ext_id}: invalid minApiVersion '{min_api_override}'")
        if min_api < 1:
            fail(f"{ext_id}: minApiVersion must be >= 1")

        downloads = max(0, int(override.get("downloads", 0) or 0))
        rating = float(override.get("rating", 0.0) or 0.0)
        rating = max(0.0, min(5.0, rating))
        rating_count = max(0, int(override.get("ratingCount", 0) or 0))
        verified = False if is_community else bool(override.get("verified", False))
        featured = False if is_community else bool(override.get("featured", False))

        icon_path, screenshot_paths = collect_media(package_dir, manifest, override)
        icon_ref = ""
        if icon_path is not None:
            icon_filename = f"{ext_id}-icon{icon_path.suffix.lower()}"
            shutil.copyfile(icon_path, icons_dir / icon_filename)
            icon_ref = f"icons/{icon_filename}"
        screenshot_refs = []
        for index, shot_path in enumerate(screenshot_paths, start=1):
            shot_filename = f"{ext_id}-screenshot-{index}{shot_path.suffix.lower()}"
            shutil.copyfile(shot_path, screenshots_dir / shot_filename)
            screenshot_refs.append(f"screenshots/{shot_filename}")

        version = manifest["version"]
        asset = f"{ext_id}-{version}.novaext"
        if len(asset) > 180 or not ASSET_RE.match(asset) or ".." in asset:
            fail(f"{ext_id}: invalid asset name '{asset}'")
        asset_path = out_releases / asset
        if is_community:
            community_requires_signature = require_signature or identity is not None
            build_novaext(
                package_dir,
                asset_path,
                identity=None,
                allow_unsigned=allow_unsigned,
                require_signature=community_requires_signature,
            )
            verification = verify_novaext(
                asset_path,
                f"{ext_id} {version}",
                require_signature=community_requires_signature,
            )
            if (
                identity is not None
                and verification["signed"]
                and verification["key_id"] == identity.key_id
            ):
                fail(
                    f"community extension '{ext_id}' must be signed with the developer's own key, "
                    "not the official Nova signing key"
                )
        else:
            build_novaext(
                package_dir,
                asset_path,
                identity=identity,
                allow_unsigned=allow_unsigned,
                require_signature=require_signature,
            )
            verification = verify_novaext(
                asset_path,
                f"{ext_id} {version}",
                require_signature=require_signature or identity is not None,
                expected_public_key=identity.public_key_hex if identity is not None else None,
            )
        checksum = sha256_file(asset_path)
        checksum_lines.append(f"{checksum}  {asset}")
        download_url = f"https://github.com/{repository}/releases/download/{release_tag}/{asset}"
        entry = {
            "id": ext_id,
            "publisher": manifest["publisher"],
            "name": manifest["name"],
            "displayName": display_name,
            "description": description,
            "version": version,
            "categories": categories_out,
            "tags": tags_out,
            "icon": icon_ref,
            "screenshots": screenshot_refs,
            "languages": manifest["languages"],
            "downloads": downloads,
            "rating": round(rating, 2),
            "ratingCount": rating_count,
            "verified": verified,
            "featured": featured,
            "signed": verification["signed"],
            "community": is_community,
            "releaseTag": release_tag,
            "asset": asset,
            "downloadUrl": download_url,
            "sha256": checksum,
            "minApiVersion": min_api,
            "_repository": repository,
        }
        entries.append(entry)

    unknown = sorted(set(overrides) - seen_ids)
    for ext_id in unknown:
        print(f"warning: catalog override '{ext_id}' does not match any package", file=sys.stderr)

    entries.sort(key=lambda item: (not item["featured"], item["displayName"].lower(), item["id"]))
    catalog = {
        "schemaVersion": 1,
        "name": catalog_name,
        "repository": repository,
        "updated": updated,
        "extensions": [
            {key: value for key, value in entry.items() if not key.startswith("_")}
            for entry in entries
        ],
    }
    catalog_bytes = (json.dumps(catalog, indent=2, ensure_ascii=False) + "\n").encode("utf-8")
    (out_site / "extensions" / "index.json").write_bytes(catalog_bytes)
    (out_releases / "extensions-catalog.json").write_bytes(catalog_bytes)

    checksum_lines.sort(key=lambda line: line.split("  ", 1)[1])
    checksum_text = "\n".join(checksum_lines) + "\n"
    with (out_releases / "SHA256SUMS.txt").open("w", encoding="utf-8", newline="\n") as handle:
        handle.write(checksum_text)

    release_notes_lines = [
        f"# {catalog_name} — {release_tag}",
        "",
        f"Catalog: {catalog_url}",
        f"Generated: {updated}",
        "",
        "## Packages",
        "",
        "| Extension | Version | Asset | SHA256 |",
        "| --- | --- | --- | --- |",
    ]
    for entry in entries:
        release_notes_lines.append(
            f"| {entry['displayName']} (`{entry['id']}`) | {entry['version']} | "
            f"`{entry['asset']}` | `{entry['sha256']}` |"
        )
    release_notes_lines.append("")
    with (out_releases / "RELEASE_NOTES.md").open("w", encoding="utf-8", newline="\n") as handle:
        handle.write("\n".join(release_notes_lines))

    (out_site / ".nojekyll").write_bytes(b"")
    (out_site / "style.css").write_bytes((TEMPLATE_DIR / "style.css").read_bytes())
    template = (TEMPLATE_DIR / "index.template.html").read_text(encoding="utf-8")
    total_downloads = sum(entry["downloads"] for entry in entries)
    cards = "\n".join(render_card(entry) for entry in entries)
    replacements = {
        "{{TITLE}}": html.escape(site_title),
        "{{DESCRIPTION}}": html.escape(site_description),
        "{{REPOSITORY}}": html.escape(repository),
        "{{RELEASE_TAG}}": html.escape(release_tag),
        "{{CATALOG_URL}}": html.escape(catalog_url),
        "{{UPDATED}}": html.escape(updated),
        "{{EXTENSION_COUNT}}": str(len(entries)),
        "{{TOTAL_DOWNLOADS}}": format_count(total_downloads),
        "{{CARDS}}": cards,
    }
    for key, value in replacements.items():
        template = template.replace(key, value)
    (out_site / "index.html").write_bytes(template.encode("utf-8"))

    return {
        "catalog": catalog,
        "site_dir": out_site,
        "releases_dir": out_releases,
        "catalog_url": catalog_url,
        "community_count": sum(1 for entry in entries if entry["community"]),
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--config", type=Path, default=DEFAULT_CONFIG)
    parser.add_argument("--examples", type=Path, default=DEFAULT_EXAMPLES)
    parser.add_argument(
        "--community",
        type=Path,
        default=DEFAULT_COMMUNITY,
        help="Directory containing developer-submitted extension packages",
    )
    parser.add_argument("--out-site", type=Path, default=ROOT / "dist" / "extension-site")
    parser.add_argument("--out-releases", type=Path, default=ROOT / "dist" / "extension-releases")
    parser.add_argument(
        "--signing-key",
        type=Path,
        default=None,
        help=f"Private Ed25519 signing key file (or set {SIGNING_KEY_ENV})",
    )
    parser.add_argument(
        "--require-signature",
        action="store_true",
        help=(
            "Fail unless official packages are freshly signed and community packages "
            "carry a valid developer signature"
        ),
    )
    parser.add_argument(
        "--allow-unsigned",
        action="store_true",
        help="Build unsigned packages when no signing key is supplied (pull request validation)",
    )
    args = parser.parse_args()
    try:
        result = build(
            args.config.resolve(),
            args.examples.resolve(),
            args.out_site.resolve(),
            args.out_releases.resolve(),
            signing_key=resolve_signing_key_text(args.signing_key),
            require_signature=args.require_signature,
            allow_unsigned=args.allow_unsigned,
            community_dir=args.community.resolve(),
        )
    except BuildError as error:
        print(f"error: {error}", file=sys.stderr)
        return 1

    entries = result["catalog"]["extensions"]
    print(f"Built {len(entries)} extension package(s).")
    community_count = result["community_count"]
    if community_count:
        print(
            f"  {len(entries) - community_count} official, {community_count} community"
        )
    for entry in entries:
        asset_path = result["releases_dir"] / entry["asset"]
        signature_note = "signed" if entry.get("signed") else "UNSIGNED"
        print(
            f"  {entry['id']} v{entry['version']}  {signature_note}  "
            f"{asset_path.stat().st_size:,} bytes  sha256 {entry['sha256'][:12]}..."
        )
    print(f"Catalog site: {result['site_dir']}")
    print(f"Release assets: {result['releases_dir']}")
    print(f"Catalog URL: {result['catalog_url']}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
