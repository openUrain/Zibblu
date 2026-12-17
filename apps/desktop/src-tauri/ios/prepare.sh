#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."

if [[ ! -f src-tauri/gen/apple/project.yml ]]; then
  npm run tauri -- ios init "$@"
fi

icons=$(mktemp -d)
trap 'rm -rf "$icons"' EXIT
npm run tauri -- icon src-tauri/icons/icon.svg --ios-color '#087cf0' --output "$icons"
cp "$icons"/ios/*.png src-tauri/gen/apple/Assets.xcassets/AppIcon.appiconset/
cp src-tauri/ios/ZibbluNative.swift src-tauri/ios/PrivacyInfo.xcprivacy src-tauri/gen/apple/Sources/

project=src-tauri/gen/apple/project.yml
python3 - "$project" <<'PY'
import sys
from pathlib import Path

path = Path(sys.argv[1])
spec = path.read_text()
marker = "\ntargets:\n"
old_family = '    TARGETED_DEVICE_FAMILY: "1"'
family = '    TARGETED_DEVICE_FAMILY: "1,2"'
if old_family in spec:
    path.write_text(spec.replace(old_family, family))
elif family not in spec:
    assert spec.count(marker) == 1
    path.write_text(spec.replace(marker, "\nsettings:\n  base:\n    SWIFT_VERSION: '5.0'\n" + family + "\n" + marker))
PY
python3 - "$project" <<'PY_ENTITLEMENTS'
import re
import sys
from pathlib import Path

path = Path(sys.argv[1])
source = path.read_text()
entitlement = "      properties:\n        com.apple.developer.associated-domains:\n          - applinks:zibblu-api.openurain.com\n"
if entitlement not in source:
    marker = r"(^    entitlements:\n      path: [^\n]+\.entitlements\n)"
    source, count = re.subn(marker, lambda match: match.group(1) + entitlement, source, flags=re.M)
    assert count == 1, "Expected exactly one iOS app entitlement block"
    path.write_text(source)
PY_ENTITLEMENTS
xcodegen generate --spec "$project"
