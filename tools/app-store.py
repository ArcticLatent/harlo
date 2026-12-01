#!/usr/bin/env python3
"""The iPhone app's App Store page, through the App Store Connect API.

    python3 tools/app-store.py status

`status` only reads: the app's App Store versions and their states, the
newest builds, and for each version that is live or can still be edited its
texts' lengths and its screenshots. It prints no contact details.

Run by .github/workflows/app-store.yml, which gives it the key the iOS
workflow signs with: ASC_KEY_ID, ASC_ISSUER_ID and ASC_KEY_P8 (the .p8's
text) in the environment. The key is never printed. Needs PyJWT and
cryptography.
"""

import json
import os
import sys
import time
import urllib.error
import urllib.parse
import urllib.request

API = "https://api.appstoreconnect.apple.com"
BUNDLE = "com.arcticlatent.harlo"
# States in which a version's page can still be changed.
EDITABLE = {
    "PREPARE_FOR_SUBMISSION",
    "DEVELOPER_REJECTED",
    "REJECTED",
    "METADATA_REJECTED",
    "INVALID_BINARY",
}


class Refused(Exception):
    """App Store Connect answered with an error."""


def token():
    import jwt

    kid = "".join(os.environ["ASC_KEY_ID"].split())
    issuer = "".join(os.environ["ASC_ISSUER_ID"].split())
    key = os.environ["ASC_KEY_P8"].replace("\r", "")
    now = int(time.time())
    claims = {"iss": issuer, "iat": now, "exp": now + 900, "aud": "appstoreconnect-v1"}
    return jwt.encode(claims, key, algorithm="ES256", headers={"kid": kid})


class Connect:
    """Signed requests to App Store Connect."""

    def __init__(self):
        self.bearer = token()

    def call(self, method, path, body=None, query=None):
        url = path if path.startswith("https://") else API + path
        if query:
            url += "?" + urllib.parse.urlencode(query)
        data = json.dumps(body).encode() if body is not None else None
        request = urllib.request.Request(url, data=data, method=method)
        request.add_header("Authorization", f"Bearer {self.bearer}")
        if data is not None:
            request.add_header("Content-Type", "application/json")
        try:
            with urllib.request.urlopen(request, timeout=60) as answer:
                text = answer.read().decode()
        except urllib.error.HTTPError as error:
            text = error.read().decode(errors="replace")
            try:
                problems = json.loads(text).get("errors", [])
                detail = "; ".join(f"{p.get('title')}: {p.get('detail')}" for p in problems)
            except ValueError:
                detail = text[:300]
            raise Refused(f"{method} {path}: HTTP {error.code}: {detail}") from None
        return json.loads(text) if text else {}

    def get(self, path, **query):
        return self.call("GET", path, query=query)

    def every(self, path, **query):
        """All pages of a list."""
        page = self.get(path, **query)
        rows = list(page.get("data", []))
        while page.get("links", {}).get("next"):
            page = self.call("GET", page["links"]["next"])
            rows += page.get("data", [])
        return rows


def state_of(version):
    attributes = version["attributes"]
    return attributes.get("appVersionState") or attributes.get("appStoreState") or "?"


def the_app(connect):
    apps = connect.get("/v1/apps", **{"filter[bundleId]": BUNDLE})["data"]
    if not apps:
        raise Refused(f"no app with bundle id {BUNDLE}")
    return apps[0]


def status(connect):
    app = the_app(connect)
    print(f"App: {app['attributes'].get('name')} ({BUNDLE}), primary locale {app['attributes'].get('primaryLocale')}")

    print("\nApp Store versions:")
    versions = connect.every(f"/v1/apps/{app['id']}/appStoreVersions", limit=20)
    for version in versions:
        attributes = version["attributes"]
        build = "no build"
        try:
            attached = connect.get(f"/v1/appStoreVersions/{version['id']}/build").get("data")
            if attached:
                build = f"build {attached['attributes'].get('version')}"
        except Refused as error:
            build = f"build unknown ({error})"
        print(
            f"  {attributes.get('versionString')}: {state_of(version)}, {build}, "
            f"release {attributes.get('releaseType')}, created {attributes.get('createdDate')}"
        )

    print("\nNewest builds:")
    builds = connect.get(
        "/v1/builds",
        **{
            "filter[app]": app["id"],
            "sort": "-uploadedDate",
            "limit": 8,
            "include": "preReleaseVersion,buildBetaDetail",
        },
    )
    included = {(row["type"], row["id"]): row for row in builds.get("included", [])}
    for build in builds["data"]:
        attributes = build["attributes"]
        relations = build.get("relationships", {})

        def related(name):
            link = (relations.get(name) or {}).get("data")
            return included.get((link["type"], link["id"]), {}).get("attributes", {}) if link else {}

        print(
            f"  build {attributes.get('version')} of {related('preReleaseVersion').get('version')}: "
            f"{attributes.get('processingState')}, uploaded {attributes.get('uploadedDate')}, "
            f"expired {attributes.get('expired')}, encryption answered "
            f"{attributes.get('usesNonExemptEncryption') is not None}, "
            f"testers outside {related('buildBetaDetail').get('externalBuildState')}"
        )

    for version in versions:
        if state_of(version) not in EDITABLE | {"READY_FOR_SALE", "PENDING_DEVELOPER_RELEASE", "WAITING_FOR_REVIEW", "IN_REVIEW", "READY_FOR_REVIEW"}:
            continue
        print(f"\nPage of {version['attributes'].get('versionString')} ({state_of(version)}):")
        for local in connect.every(f"/v1/appStoreVersions/{version['id']}/appStoreVersionLocalizations"):
            attributes = local["attributes"]
            lengths = ", ".join(
                f"{name} {len(attributes.get(name) or '')}"
                for name in ("description", "keywords", "whatsNew", "promotionalText")
            )
            urls = ", ".join(
                f"{name} {'set' if attributes.get(name) else 'empty'}" for name in ("supportUrl", "marketingUrl")
            )
            print(f"  {attributes.get('locale')}: characters: {lengths}; {urls}")
            sets = connect.every(
                f"/v1/appStoreVersionLocalizations/{local['id']}/appScreenshotSets"
            )
            for group in sets:
                shots = connect.every(f"/v1/appScreenshotSets/{group['id']}/appScreenshots")
                print(f"    {group['attributes'].get('screenshotDisplayType')}: {len(shots)} screenshots")
                for shot in shots:
                    attributes = shot["attributes"]
                    asset = attributes.get("imageAsset") or {}
                    delivery = (attributes.get("assetDeliveryState") or {}).get("state")
                    print(
                        f"      {attributes.get('fileName')}: {asset.get('width')} x {asset.get('height')}, {delivery}"
                    )
        try:
            detail = connect.get(f"/v1/appStoreVersions/{version['id']}/appStoreReviewDetail").get("data")
        except Refused:
            detail = None
        if detail:
            attributes = detail["attributes"]
            given = [name for name, value in attributes.items() if value not in (None, "", False)]
            print(f"  For the reviewer: given: {', '.join(sorted(given)) or 'nothing'}")
        else:
            print("  For the reviewer: nothing given")

    print("\nSubmissions for review:")
    try:
        submissions = connect.get(
            "/v1/reviewSubmissions", **{"filter[app]": app["id"], "filter[platform]": "IOS", "limit": 5}
        )["data"]
        for submission in submissions:
            attributes = submission["attributes"]
            print(f"  {attributes.get('state')}, submitted {attributes.get('submittedDate')}")
        if not submissions:
            print("  none")
    except Refused as error:
        print(f"  unknown ({error})")


def main():
    actions = {"status": status}
    if len(sys.argv) != 2 or sys.argv[1] not in actions:
        print(f"usage: app-store.py {'|'.join(actions)}", file=sys.stderr)
        return 2
    for name in ("ASC_KEY_ID", "ASC_ISSUER_ID", "ASC_KEY_P8"):
        if not os.environ.get(name):
            print(f"app-store: {name} is not set", file=sys.stderr)
            return 2
    try:
        actions[sys.argv[1]](Connect())
    except Refused as error:
        print(f"app-store: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
