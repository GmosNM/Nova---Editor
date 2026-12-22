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
import sys
import zipfile
from datetime import datetime, timezone
from pathlib import Path, PurePosixPath

ROOT = Path(__file__).resolve().parent.parent
DEFAULT_CONFIG = ROOT / "extension-catalog" / "catalog.json"
DEFAULT_EXAMPLES = ROOT / "examples" / "extensions"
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


def build_novaext(package_dir: Path, destination: Path) -> None:
    files: list[tuple[PurePosixPath, Path]] = []
    for path in sorted(package_dir.rglob("*")):
        if path.is_symlink() or not path.is_file():
            continue
        relative = path.relative_to(package_dir)
        if any(part in EXCLUDED_PARTS for part in relative.parts):
            continue
        if path.suffix.lower() in EXCLUDED_SUFFIXES:
            continue
        files.append((PurePosixPath(*relative.parts), path))
    if not files:
        fail(f"{package_dir.name}: package directory is empty")
    relative_names = {str(item[0]) for item in files}
    if "extension.json" not in relative_names:
        fail(f"{package_dir.name}: package root has no extension.json")

    destination.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(destination, "w") as archive:
        for relative, path in files:
            data = path.read_bytes()
            info = zipfile.ZipInfo(
                relative.as_posix(),
                date_time=FIXED_ZIP_TIME,
            )
            info.compress_type = zipfile.ZIP_DEFLATED
            info.create_system = 3
            info.external_attr = (0o644 & 0xFFFF) << 16
            archive.writestr(info, data, compress_type=zipfile.ZIP_DEFLATED, compresslevel=9)


def verify_novaext(path: Path, label: str) -> None:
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
    if entry["verified"]:
        badges.append('<span class="badge verified">Nova verified</span>')
    if entry["featured"]:
        badges.append('<span class="badge featured">Featured</span>')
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


def build(config_path: Path, examples_dir: Path, out_site: Path, out_releases: Path) -> dict:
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
    package_dirs = sorted(
        path
        for path in examples_dir.iterdir()
        if path.is_dir() and (path / "extension.json").is_file()
    )
    if not package_dirs:
        fail(f"no extension packages found in {examples_dir}")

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

    for package_dir in package_dirs:
        manifest = parse_manifest(package_dir)
        ext_id = manifest["id"]
        if ext_id in seen_ids:
            fail(f"duplicate extension id '{ext_id}' ({package_dir.name})")
        seen_ids.add(ext_id)
        override = overrides.get(ext_id, {})
        if not isinstance(override, dict):
            fail(f"catalog override for '{ext_id}' must be an object")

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
        verified = bool(override.get("verified", False))
        featured = bool(override.get("featured", False))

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
        build_novaext(package_dir, asset_path)
        verify_novaext(asset_path, f"{ext_id} {version}")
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
            "downloads": downloads,
            "rating": round(rating, 2),
            "ratingCount": rating_count,
            "verified": verified,
            "featured": featured,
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
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--config", type=Path, default=DEFAULT_CONFIG)
    parser.add_argument("--examples", type=Path, default=DEFAULT_EXAMPLES)
    parser.add_argument("--out-site", type=Path, default=ROOT / "dist" / "extension-site")
    parser.add_argument("--out-releases", type=Path, default=ROOT / "dist" / "extension-releases")
    args = parser.parse_args()
    try:
        result = build(
            args.config.resolve(),
            args.examples.resolve(),
            args.out_site.resolve(),
            args.out_releases.resolve(),
        )
    except BuildError as error:
        print(f"error: {error}", file=sys.stderr)
        return 1

    entries = result["catalog"]["extensions"]
    print(f"Built {len(entries)} extension package(s).")
    for entry in entries:
        asset_path = result["releases_dir"] / entry["asset"]
        print(
            f"  {entry['id']} v{entry['version']}  "
            f"{asset_path.stat().st_size:,} bytes  sha256 {entry['sha256'][:12]}..."
        )
    print(f"Catalog site: {result['site_dir']}")
    print(f"Release assets: {result['releases_dir']}")
    print(f"Catalog URL: {result['catalog_url']}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
