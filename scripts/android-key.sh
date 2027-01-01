#!/usr/bin/env bash
# The key Halo Music for Android is signed with. Run it once, at your own computer:
#
#   bash scripts/android-key.sh
#
# 1. makes the key and a random password in ~/Halo-signing-key (never shown);
# 2. gives both to this repository's GitHub secrets, for release.yml;
# 3. makes target/Halo-Music-carry-over.apk, which moves a phone with a test
#    build (signed with this computer's debug key) to the new key, data kept.
#
# KEEP A COPY OF THAT FOLDER SOMEWHERE SAFE. Without the key nobody can update
# Halo Music any more. Running this again uses the key that is there.
#
# Parts: --no-github leaves out 2, --no-apk leaves out 3.
# HALO_KEY_DIR: another folder. HALO_APK: an APK for 3 instead of building it.
set -euo pipefail
umask 077

github=1 apk=1
for a in "$@"; do
  case "$a" in
    --no-github) github= ;;
    --no-apk) apk= ;;
    *) echo "Unknown: $a (there are --no-github and --no-apk)" >&2; exit 2 ;;
  esac
done

repo=$(cd "$(dirname "$0")/.." && pwd)
dir=${HALO_KEY_DIR:-$HOME/Halo-signing-key}
key=$dir/halo.p12 secret=$dir/password.txt
debug=$HOME/.android/debug.keystore
stop() { echo "Stopped: $*" >&2; exit 1; }
need() { command -v "$1" > /dev/null || stop "$1 is missing. $2"; }

case "$(realpath -m "$dir")/" in "$repo"/*) stop "the key must not be inside the project." ;; esac
need keytool "It comes with Java (sudo apt install default-jdk-headless)."
cd "$repo"
if [ -n "$github" ]; then
  need gh "See https://cli.github.com"
  gh auth status > /dev/null 2>&1 || stop "gh isn't signed in. Run: gh auth login"
  to=$(gh repo view --json nameWithOwner -q .nameWithOwner)
  there=$(gh secret list -R "$to" --json name -q '.[].name')
  # A second key would lock out everyone who has Halo from the first.
  if [ ! -f "$key" ] && grep -qx HALO_ANDROID_KEY <<< "$there"; then
    stop "$to already has a signing key, but it isn't in $dir. Put your copy of that folder there first."
  fi
fi

if [ -f "$key" ]; then
  [ -s "$secret" ] || stop "$key is there, but its password ($secret) isn't."
  echo "Using the key in $dir"
else
  [ ! -e "$secret" ] || stop "$secret is there without its key. Look at that folder first."
  mkdir -p "$dir"
  head -c 32 /dev/urandom | base64 | tr -d '/+=\n' > "$secret"
  HALO_PW=$(cat "$secret") keytool -genkeypair -keystore "$key" -storetype PKCS12 -storepass:env HALO_PW \
    -alias halo -keyalg RSA -keysize 4096 -validity 36500 -dname "CN=Halo Music" 2> /dev/null \
    || { rm -f "$key" "$secret"; stop "keytool couldn't make the key."; }
  cat > "$dir/READ ME.txt" <<'T'
The key that signs Halo Music for Android, and its password.

Keep a copy of this whole folder somewhere safe (a USB stick, a password
manager). Show it to nobody and never put it on GitHub.
Without it nobody can update Halo Music any more: everyone would have to
uninstall it and lose their playlists and statistics.
T
  echo "Made the key in $dir"
fi
export HALO_PW
HALO_PW=$(cat "$secret")
cert=$(keytool -exportcert -keystore "$key" -storepass:env HALO_PW -alias halo 2> /dev/null | sha256sum | cut -d' ' -f1)

if [ -n "$github" ]; then
  base64 -w0 "$key" | gh secret set HALO_ANDROID_KEY -R "$to"
  printf %s "$HALO_PW" | gh secret set HALO_ANDROID_KEY_PASSWORD -R "$to"
  # Not secret: releases check that they are signed with this key and no other.
  gh variable set HALO_ANDROID_CERT -R "$to" --body "$cert"
  echo "GitHub ($to) has the key: releases now come with APKs."
fi

if [ -n "$apk" ]; then
  [ -f "$debug" ] || stop "no test key on this computer ($debug), so there is nothing to carry over."
  sdk=${ANDROID_HOME:-$HOME/Android/Sdk}
  tools=$(ls -d "$sdk"/build-tools/* | sort -V | tail -1)
  out=$repo/target/Halo-Music-carry-over.apk
  work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
  from=${HALO_APK:-}
  if [ -z "$from" ]; then
    echo "Building the APK for your phone (a few minutes)…"
    (umask 022; env -u HALO_PW sh android/gradlew -p android :app:assembleRelease -Pabis=arm64-v8a --console=plain -q)
    from=$(ls android/app/build/outputs/apk/release/*.apk | head -1)
  fi
  "$tools/zipalign" -f -P 16 4 "$from" "$work/a.apk"
  # The test key vouches for the new one (from Android 9 on; otherwise only from 13).
  "$tools/apksigner" rotate --out "$work/line" \
    --old-signer --ks "$debug" --ks-key-alias androiddebugkey --ks-pass pass:android \
    --new-signer --ks "$key" --ks-key-alias halo --ks-pass env:HALO_PW
  "$tools/apksigner" sign --out "$work/b.apk" --lineage "$work/line" --rotation-min-sdk-version 28 --v4-signing-enabled false \
    --ks "$debug" --ks-key-alias androiddebugkey --ks-pass pass:android \
    --next-signer --ks "$key" --ks-key-alias halo --ks-pass env:HALO_PW "$work/a.apk"
  "$tools/apksigner" verify "$work/b.apk"
  mkdir -p "$repo/target"; install -m 644 "$work/b.apk" "$out"
  echo "For your phone: $out"
fi

echo
echo "Now keep a copy of $dir somewhere safe."
