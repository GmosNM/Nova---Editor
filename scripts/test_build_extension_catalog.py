#!/usr/bin/env python3
"""Focused tests for community extension catalog packaging."""

from __future__ import annotations

import importlib.util
import json
import shutil
import subprocess
import tempfile
import unittest
import zipfile
from pathlib import Path

SCRIPT = Path(__file__).resolve().parent / "build-extension-catalog.py"
SPEC = importlib.util.spec_from_file_location("build_extension_catalog", SCRIPT)
catalog = importlib.util.module_from_spec(SPEC)
assert SPEC.loader is not None
SPEC.loader.exec_module(catalog)


def generate_key() -> str:
    result = subprocess.run(
        ["openssl", "genpkey", "-algorithm", "ED25519", "-outform", "DER"],
        capture_output=True,
        check=False,
    )
    if result.returncode != 0:
        raise unittest.SkipTest(
            "OpenSSL is required for extension catalog generator tests: "
            + result.stderr.decode("utf-8", "replace")
        )
    return catalog.PRIVATE_KEY_PREFIX + result.stdout.hex()


def write_manifest(package_dir: Path, publisher: str, name: str) -> None:
    package_dir.mkdir(parents=True, exist_ok=True)
    manifest = {
        "name": name,
        "publisher": publisher,
        "displayName": name.title(),
        "description": "Test package",
        "version": "1.0.0",
        "apiVersion": 2,
        "categories": ["Testing"],
    }
    (package_dir / "extension.json").write_text(json.dumps(manifest), encoding="utf-8")
    (package_dir / "README.md").write_text("Test extension\n", encoding="utf-8")


def sign_package(package_dir: Path, key_text: str) -> None:
    identity = catalog.SigningIdentity(key_text)
    try:
        digest = catalog.digest_for_package_files(catalog.collect_package_files(package_dir))
        (package_dir / catalog.SIGNATURE_FILE).write_bytes(
            identity.signature_file_for_digest(digest)
        )
    finally:
        identity.close()


def signature_public_key(asset: Path) -> str:
    with zipfile.ZipFile(asset) as archive:
        metadata = json.loads(archive.read(catalog.SIGNATURE_FILE).decode("utf-8"))
    return metadata["public_key"]


class CommunityCatalogTests(unittest.TestCase):
    def setUp(self) -> None:
        self.root = Path(tempfile.mkdtemp(prefix="nova-community-test-"))
        self.addCleanup(lambda: shutil.rmtree(self.root, ignore_errors=True))
        self.config_path = self.root / "catalog.json"
        self.examples = self.root / "examples"
        self.community = self.root / "community"
        self.out_site = self.root / "site"
        self.out_releases = self.root / "releases"
        self.official_pkg = self.examples / "nova-official"
        write_manifest(self.official_pkg, "nova", "official")
        self.community_pkg = self.community / "acme-demo"
        write_manifest(self.community_pkg, "acme", "demo")
        self.write_config({})
        self.official_key = generate_key()
        self.developer_key = generate_key()

    def write_config(self, overrides: dict) -> None:
        config = {
            "name": "Nova Extensions",
            "repository": "example/nova",
            "releaseTag": "extensions-v1",
            "extensions": overrides,
        }
        self.config_path.write_text(json.dumps(config), encoding="utf-8")

    def build(self, **kwargs):
        return catalog.build(
            self.config_path,
            self.examples,
            self.out_site,
            self.out_releases,
            community_dir=self.community,
            **kwargs,
        )

    def test_community_preserves_developer_signature_and_official_is_resigned(self) -> None:
        sign_package(self.community_pkg, self.developer_key)
        self.write_config({"nova.official": {"verified": True}})
        result = self.build(signing_key=self.official_key, require_signature=True)
        entries = {entry["id"]: entry for entry in result["catalog"]["extensions"]}
        self.assertFalse(entries["nova.official"]["community"])
        self.assertTrue(entries["nova.official"]["verified"])
        self.assertTrue(entries["acme.demo"]["community"])
        self.assertFalse(entries["acme.demo"]["verified"])
        self.assertTrue(entries["acme.demo"]["signed"])
        self.assertEqual(result["community_count"], 1)

        official_identity = catalog.SigningIdentity(self.official_key)
        try:
            official_public_key = official_identity.public_key_hex
        finally:
            official_identity.close()
        developer_identity = catalog.SigningIdentity(self.developer_key)
        try:
            developer_public_key = developer_identity.public_key_hex
        finally:
            developer_identity.close()
        official_asset = self.out_releases / entries["nova.official"]["asset"]
        community_asset = self.out_releases / entries["acme.demo"]["asset"]
        self.assertEqual(signature_public_key(official_asset), official_public_key)
        self.assertEqual(signature_public_key(community_asset), developer_public_key)
        html = (self.out_site / "index.html").read_text(encoding="utf-8")
        self.assertIn("badge community", html)
        self.assertIn("Publish your extension", html)

    def test_unsigned_community_rejected_for_publish_but_allowed_for_pr(self) -> None:
        with self.assertRaisesRegex(catalog.BuildError, "has no extension.sig"):
            self.build(signing_key=self.official_key, require_signature=True)
        pr_result = self.build(allow_unsigned=True)
        entries = {entry["id"]: entry for entry in pr_result["catalog"]["extensions"]}
        self.assertFalse(entries["acme.demo"]["signed"])

    def test_community_cannot_be_verified_or_featured(self) -> None:
        sign_package(self.community_pkg, self.developer_key)
        for flag in ("verified", "featured"):
            with self.subTest(flag=flag):
                self.write_config({"acme.demo": {flag: True}})
                with self.assertRaisesRegex(
                    catalog.BuildError, "cannot be marked verified|featured"
                ):
                    self.build(signing_key=self.official_key, require_signature=True)

    def test_community_rejects_official_signing_key(self) -> None:
        sign_package(self.community_pkg, self.official_key)
        with self.assertRaisesRegex(catalog.BuildError, "developer's own key"):
            self.build(signing_key=self.official_key, require_signature=True)

    def test_community_rejects_reserved_publisher_duplicate_id_and_private_key(self) -> None:
        sign_package(self.community_pkg, self.developer_key)

        reserved = self.community / "nova-fake"
        write_manifest(reserved, "nova", "fake")
        with self.assertRaisesRegex(catalog.BuildError, "reserved 'nova' publisher"):
            self.build(allow_unsigned=True)
        shutil.rmtree(reserved)

        write_manifest(self.examples / "acme-demo", "acme", "demo")
        with self.assertRaisesRegex(catalog.BuildError, "duplicate extension id"):
            self.build(allow_unsigned=True)
        shutil.rmtree(self.examples / "acme-demo")

        (self.community_pkg / "nova-key.txt").write_text(self.developer_key, encoding="utf-8")
        with self.assertRaisesRegex(catalog.BuildError, "private signing key"):
            self.build(allow_unsigned=True)


if __name__ == "__main__":
    unittest.main()
