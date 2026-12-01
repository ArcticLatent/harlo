#!/usr/bin/env python3
"""The iPhone app's App Store page, through the App Store Connect API.

    python3 tools/app-store.py status
    python3 tools/app-store.py texts
    python3 tools/app-store.py prepare VERSION BUILD
    python3 tools/app-store.py submit VERSION

`status` only reads: the app's App Store versions and their states, the
newest builds, and for each version that is live, in review or can still be
edited its texts' lengths and its screenshots. It prints no contact details.

`texts` prints the public texts of the newest version (its name and
subtitle too), to write the next ones from.

`prepare` makes the App Store version VERSION ready to be sent for review,
from what packaging/app-store holds: it creates the version when there is
none to edit, attaches build BUILD (which must be of that version and
processed), writes each `<locale>/*.txt` that exists (whats-new,
description, promotional-text, keywords) and replaces the 6.9-inch
screenshots with `<locale>/screenshots/*.png`, in the order of their names.
Other screenshot sizes are removed, so the App Store scales these down.
Nothing is sent for review.

`submit` sends the prepared version for review. It can't be taken back
from here; cancel a submission in App Store Connect.

Run by .github/workflows/app-store.yml, which gives it the key the iOS
workflow signs with: ASC_KEY_ID, ASC_ISSUER_ID and ASC_KEY_P8 (the .p8's
text) in the environment. The key is never printed. Needs PyJWT and
cryptography.
"""

import hashlib
import json
import os
import sys
import time
import urllib.error
import urllib.parse
import urllib.request

API = "https://api.appstoreconnect.apple.com"
BUNDLE = "com.arcticlatent.harlo"
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
PAGE = os.path.join(ROOT, "packaging", "app-store")
# The size the App Store asks for; it scales these down for smaller phones.
# (The API has no name of its own for 6.9 inches: 1320 x 2868 goes here.)
PHONE_SET = "APP_IPHONE_67"
PHONE_SIZES = {(1320, 2868), (1290, 2796), (1260, 2736)}
# A text file of packaging/app-store/<locale> and the field it fills.
TEXTS = {
    "whats-new.txt": "whatsNew",
    "description.txt": "description",
    "promotional-text.txt": "promotionalText",
    "keywords.txt": "keywords",
}
# States a version can be read in but no longer changed.
SHOWN = {"READY_FOR_DISTRIBUTION", "READY_FOR_SALE", "PENDING_DEVELOPER_RELEASE", "WAITING_FOR_REVIEW", "IN_REVIEW", "READY_FOR_REVIEW", "ACCEPTED"}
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
        self.bearer, self.signed = token(), time.monotonic()

    def call(self, method, path, body=None, query=None):
        # A token lasts fifteen minutes; uploads can take longer.
        if time.monotonic() - self.signed > 600:
            self.bearer, self.signed = token(), time.monotonic()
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

    def post(self, kind, attributes=None, **related):
        """Creates a `kind` with these attributes and relationships."""
        data = {"type": kind}
        if attributes:
            data["attributes"] = attributes
        if related:
            data["relationships"] = {
                name: {"data": {"type": target[0], "id": target[1]}} for name, target in related.items()
            }
        return self.call("POST", f"/v1/{kind}", body={"data": data})["data"]

    def patch(self, kind, identifier, attributes):
        body = {"data": {"type": kind, "id": identifier, "attributes": attributes}}
        return self.call("PATCH", f"/v1/{kind}/{identifier}", body=body)["data"]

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
        if state_of(version) not in EDITABLE | SHOWN:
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


def texts(connect):
    app = the_app(connect)
    versions = connect.every(f"/v1/apps/{app['id']}/appStoreVersions", limit=20)
    if not versions:
        raise Refused("no App Store version yet")
    version = versions[0]
    print(f"Version {version['attributes'].get('versionString')} ({state_of(version)})")
    for info in connect.every(f"/v1/apps/{app['id']}/appInfos"):
        for local in connect.every(f"/v1/appInfos/{info['id']}/appInfoLocalizations"):
            attributes = local["attributes"]
            print(f"\n[{attributes.get('locale')}] name: {attributes.get('name')}")
            print(f"[{attributes.get('locale')}] subtitle: {attributes.get('subtitle')}")
        break
    for local in connect.every(f"/v1/appStoreVersions/{version['id']}/appStoreVersionLocalizations"):
        attributes = local["attributes"]
        for name in ("promotionalText", "description", "keywords", "whatsNew"):
            print(f"\n[{attributes.get('locale')}] {name}:\n{attributes.get(name) or ''}")


def png_size(data):
    """A PNG's width and height, from its header."""
    if data[:8] != b"\x89PNG\r\n\x1a\n" or data[12:16] != b"IHDR":
        raise Refused("not a PNG")
    return int.from_bytes(data[16:20], "big"), int.from_bytes(data[20:24], "big")


def page_of(locale):
    """What packaging/app-store holds for a locale: its texts and screenshots."""
    folder = os.path.join(PAGE, locale)
    texts = {}
    for name, field in TEXTS.items():
        path = os.path.join(folder, name)
        if os.path.exists(path):
            with open(path, encoding="utf-8") as file:
                texts[field] = file.read().strip()
    shots = []
    pictures = os.path.join(folder, "screenshots")
    if os.path.isdir(pictures):
        for name in sorted(os.listdir(pictures)):
            if not name.endswith(".png"):
                continue
            with open(os.path.join(pictures, name), "rb") as file:
                data = file.read()
            size = png_size(data)
            if size not in PHONE_SIZES:
                raise Refused(f"{locale}/screenshots/{name} is {size[0]} x {size[1]}, not a 6.9-inch size")
            shots.append((name, data))
    return texts, shots


def editable(connect, app, wanted):
    """The version that can be edited, made when there is none."""
    versions = connect.every(f"/v1/apps/{app['id']}/appStoreVersions", limit=20)
    open_ones = [v for v in versions if state_of(v) in EDITABLE]
    for version in open_ones:
        if version["attributes"].get("versionString") == wanted:
            print(f"Version {wanted} is there ({state_of(version)})")
            return version
    if open_ones:
        # One version at a time can be in preparation: it takes the new number.
        version = open_ones[0]
        print(f"Version {version['attributes'].get('versionString')} ({state_of(version)}) becomes {wanted}")
        return connect.patch("appStoreVersions", version["id"], {"versionString": wanted})
    live = next((v for v in versions if state_of(v) in SHOWN), None)
    release = (live or {}).get("attributes", {}).get("releaseType") or "AFTER_APPROVAL"
    version = connect.post(
        "appStoreVersions",
        {"platform": "IOS", "versionString": wanted, "releaseType": release},
        app=("apps", app["id"]),
    )
    print(f"Version {wanted} created, released {release}")
    return version


def attach(connect, app, version, wanted, number):
    builds = connect.get(
        "/v1/builds",
        **{"filter[app]": app["id"], "filter[version]": number, "include": "preReleaseVersion", "limit": 5},
    )
    if not builds["data"]:
        raise Refused(f"no build {number} (it shows a few minutes after its upload)")
    build = builds["data"][0]
    trains = {row["id"]: row["attributes"].get("version") for row in builds.get("included", [])}
    link = (build.get("relationships", {}).get("preReleaseVersion") or {}).get("data") or {}
    train = trains.get(link.get("id"))
    if train != wanted:
        raise Refused(f"build {number} is of version {train}, not {wanted}")
    state = build["attributes"].get("processingState")
    if state != "VALID" or build["attributes"].get("expired"):
        raise Refused(f"build {number} can't be used: {state}, expired {build['attributes'].get('expired')}")
    body = {"data": {"type": "builds", "id": build["id"]}}
    connect.call("PATCH", f"/v1/appStoreVersions/{version['id']}/relationships/build", body=body)
    print(f"Build {number} attached")


def upload(connect, group, name, data):
    """Uploads one screenshot into a set and returns its id."""
    shot = connect.post(
        "appScreenshots", {"fileName": name, "fileSize": len(data)}, appScreenshotSet=("appScreenshotSets", group)
    )
    for part in shot["attributes"].get("uploadOperations") or []:
        chunk = data[part["offset"] : part["offset"] + part["length"]]
        request = urllib.request.Request(part["url"], data=chunk, method=part["method"])
        for header in part.get("requestHeaders") or []:
            request.add_header(header["name"], header["value"])
        try:
            urllib.request.urlopen(request, timeout=300).read()
        except urllib.error.HTTPError as error:
            raise Refused(f"uploading {name}: HTTP {error.code}") from None
    connect.patch("appScreenshots", shot["id"], {"uploaded": True, "sourceFileChecksum": hashlib.md5(data).hexdigest()})
    return shot["id"]


def settle(connect, shots):
    """Waits until the App Store has taken every uploaded screenshot."""
    waiting = dict(shots)
    give_up = time.monotonic() + 600
    while waiting:
        for identifier, name in list(waiting.items()):
            got = connect.get(f"/v1/appScreenshots/{identifier}")["data"]["attributes"]
            delivery = got.get("assetDeliveryState") or {}
            if delivery.get("state") == "COMPLETE":
                del waiting[identifier]
            elif delivery.get("state") == "FAILED":
                why = "; ".join(str(e.get("description")) for e in delivery.get("errors") or [])
                raise Refused(f"the App Store refused {name}: {why}")
        if waiting and time.monotonic() > give_up:
            raise Refused(f"the App Store is still working on {', '.join(waiting.values())}")
        if waiting:
            time.sleep(5)


def replace_shots(connect, local, shots):
    sets = connect.every(f"/v1/appStoreVersionLocalizations/{local['id']}/appScreenshotSets")
    group = None
    for existing in sets:
        kind = existing["attributes"].get("screenshotDisplayType")
        if kind == PHONE_SET:
            group = existing["id"]
            for shot in connect.every(f"/v1/appScreenshotSets/{group}/appScreenshots"):
                connect.call("DELETE", f"/v1/appScreenshots/{shot['id']}")
        elif kind.startswith("APP_IPHONE_"):
            # Older, smaller sizes would keep showing the old pictures.
            connect.call("DELETE", f"/v1/appScreenshotSets/{existing['id']}")
            print(f"  removed the {kind} screenshots")
    if group is None:
        group = connect.post(
            "appScreenshotSets",
            {"screenshotDisplayType": PHONE_SET},
            appStoreVersionLocalization=("appStoreVersionLocalizations", local["id"]),
        )["id"]
    uploaded = [(upload(connect, group, name, data), name) for name, data in shots]
    settle(connect, uploaded)
    order = {"data": [{"type": "appScreenshots", "id": identifier} for identifier, _ in uploaded]}
    connect.call("PATCH", f"/v1/appScreenshotSets/{group}/relationships/appScreenshots", body=order)
    print(f"  {len(uploaded)} screenshots: {', '.join(name for _, name in uploaded)}")


def prepare(connect, wanted, number):
    app = the_app(connect)
    version = editable(connect, app, wanted)
    attach(connect, app, version, wanted, number)
    for local in connect.every(f"/v1/appStoreVersions/{version['id']}/appStoreVersionLocalizations"):
        locale = local["attributes"].get("locale")
        texts, shots = page_of(locale)
        print(f"{locale}:")
        if texts:
            connect.patch("appStoreVersionLocalizations", local["id"], texts)
            print(f"  texts: {', '.join(f'{field} ({len(text)} characters)' for field, text in texts.items())}")
        if shots:
            replace_shots(connect, local, shots)
        if not texts and not shots:
            print(f"  nothing in packaging/app-store/{locale}: left as it is")
    print(f"\nVersion {wanted} is prepared. Nothing was sent for review.")


def submit(connect, wanted):
    app = the_app(connect)
    versions = connect.every(f"/v1/apps/{app['id']}/appStoreVersions", limit=20)
    version = next(
        (v for v in versions if v["attributes"].get("versionString") == wanted and state_of(v) in EDITABLE), None
    )
    if version is None:
        raise Refused(f"no version {wanted} waiting to be sent (run prepare first)")
    if not connect.get(f"/v1/appStoreVersions/{version['id']}/build").get("data"):
        raise Refused(f"version {wanted} has no build (run prepare first)")
    # A submission begun earlier and never sent is used again.
    begun = connect.get(
        "/v1/reviewSubmissions",
        **{"filter[app]": app["id"], "filter[platform]": "IOS", "filter[state]": "READY_FOR_REVIEW", "limit": 1},
    )["data"]
    if begun:
        submission = begun[0]
    else:
        submission = connect.post("reviewSubmissions", {"platform": "IOS"}, app=("apps", app["id"]))
        connect.post(
            "reviewSubmissionItems",
            reviewSubmission=("reviewSubmissions", submission["id"]),
            appStoreVersion=("appStoreVersions", version["id"]),
        )
    sent = connect.patch("reviewSubmissions", submission["id"], {"submitted": True})
    print(f"Version {wanted} sent for review: {sent['attributes'].get('state')}")


def main():
    actions = {"status": (status, 0), "texts": (texts, 0), "prepare": (prepare, 2), "submit": (submit, 1)}
    action, takes = actions.get(sys.argv[1] if len(sys.argv) > 1 else "", (None, 0))
    if action is None or len(sys.argv) != 2 + takes:
        print("usage: app-store.py status | texts | prepare VERSION BUILD | submit VERSION", file=sys.stderr)
        return 2
    for name in ("ASC_KEY_ID", "ASC_ISSUER_ID", "ASC_KEY_P8"):
        if not os.environ.get(name):
            print(f"app-store: {name} is not set", file=sys.stderr)
            return 2
    try:
        action(Connect(), *sys.argv[2:])
    except Refused as error:
        print(f"app-store: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
