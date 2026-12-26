#!/bin/sh
# Savonius for Mac, in one line (in the Terminal):
#
#   curl -fsSL https://zaimzamzuri.my/savonius/mac | sh
#
# Downloads the newest app from GitHub, compares it with the published SHA-256
# fingerprint, puts it into Applications (no password, no questions) and opens
# it. It needs a Mac with Apple silicon (M1 or newer) and macOS 15 or newer.
# Run it again to update: your chats, settings and keys stay where they are.
#
# The same line removes the app when this stands at its end:  | sh -s -- --remove
#
#   --remove       takes the app away. Your chats and keys stay
#   --with-keys    after --remove: takes away the keys too
#   --to FOLDER    puts the app into this folder instead of Applications
#   --from FOLDER  for tests: a folder with the zip file and its .sha256
#   --no-open      does not open the app afterwards

name='Savonius'               # scripts/brand.mjs writes the name and the addresses
id='my.zaimzamzuri.savonius'
repo='zaimzamzuri/savonius'

if [ -t 1 ]; then blue=$(printf '\033[36m') green=$(printf '\033[32m') red=$(printf '\033[31m') plain=$(printf '\033[0m'); else blue='' green='' red='' plain=''; fi
say() { echo "$blue==> $1$plain"; }
stop() { echo "$red$name was not $what. $1$plain" >&2; exit 1; }

# Nothing runs before the whole file is here: half a download does nothing.
main() {
  set -eu
  what=installed from='' to='' open=1 remove=0 keys=''
  while [ $# -gt 0 ]; do
    case "$1" in
      --remove) remove=1 what=removed ;;
      --with-keys) keys=--with-keys ;;
      --to) to=${2:?} && shift ;;
      --from) from=${2:?} && shift ;;
      --no-open) open=0 ;;
      *) stop "There is no option $1." ;;
    esac
    shift
  done
  [ "$(uname -s)" = Darwin ] || stop 'This line is for Macs. The one for Windows is on the website.'
  [ "$(id -u)" != 0 ] || stop 'Run it without sudo: the app belongs to your own account.'

  # Applications, or the one in your own folder if this account may not change that.
  folder=${to:-/Applications}
  if [ -z "$to" ] && { [ ! -w "$folder" ] || [ -e "$HOME/Applications/$name.app" ]; }; then folder=$HOME/Applications; fi
  app=$folder/$name.app
  if pgrep -U "$(id -u)" -x "$name" > /dev/null; then
    stop 'It is open: as a window, as an icon in the menu bar, or in a terminal. Quit it and run this line again.'
  fi

  if [ $remove = 1 ]; then
    [ -d "$app" ] || stop "It is not in $folder."
    # It takes back what it has changed: the start at sign-in, the command in the terminal and, if you want that, the keys.
    # shellcheck disable=SC2086 # nothing, or one word
    "$app/Contents/MacOS/$name" --clean-up $keys || stop 'It could not take back everything it has changed. Try again.'
    rm -rf "$app" "$HOME/Library/WebKit/$id" "$HOME/Library/Caches/$id" "$HOME/Library/HTTPStorages/$id" "$HOME/Library/Saved Application State/$id.savedState"
    defaults delete "$id" 2> /dev/null || true
    echo "$green==> $name is gone.$plain Your chats are still in $HOME/Library/$id. If you do not need them any more, put that folder into the Trash."
    exit 0
  fi

  mac=$(sw_vers -productVersion)
  [ "${mac%%.*}" -ge 15 ] || stop "It needs macOS 15 or newer, and this Mac has $mac. The update is free: System Settings, General, Software Update."
  [ "$(sysctl -n hw.optional.arm64 2>/dev/null || echo 0)" = 1 ] || stop 'It needs a Mac with Apple silicon (M1 or newer), and this one has an Intel processor.'

  tmp=$(mktemp -d)
  next=$folder/.$name.app.new last=$folder/.$name.app.old
  trap 'rm -rf "$tmp" "$next"' EXIT
  file=$name-mac.zip
  if [ -n "$from" ]; then
    cp "$from/$file" "$from/$file.sha256" "$tmp/"
  else
    # The address of the newest version says its number, so both files are of the same version.
    at=$(curl -fsS --retry 3 -o /dev/null -w '%{redirect_url}' "https://github.com/$repo/releases/latest") || stop 'GitHub does not answer. Is this Mac online?'
    tag=${at##*/tag/}
    case "$tag" in v[0-9]*.[0-9]*.[0-9]*) ;; *) stop 'GitHub did not say which version is the newest. Try again in a minute.' ;; esac
    say "Downloading $name ${tag#v}"
    for part in "$file" "$file.sha256"; do
      curl -fsSL --retry 3 -o "$tmp/$part" "https://github.com/$repo/releases/download/$tag/$part" || stop 'The download did not work. Try again in a minute.'
    done
  fi
  want=$(cut -d ' ' -f 1 "$tmp/$file.sha256") got=$(shasum -a 256 "$tmp/$file" | cut -d ' ' -f 1)
  if [ ${#want} != 64 ] || [ "$want" != "$got" ]; then stop 'The download does not match its published fingerprint, so it was not opened.'; fi

  say "Putting it into $folder"
  ditto -x -k "$tmp/$file" "$tmp/new"
  mkdir -p "$folder"
  rm -rf "$next" "$last"
  # Beside the old one first, so that only a whole one ever takes its place. On a full disk ditto says that all is well.
  { ditto "$tmp/new/$name.app" "$next" && codesign --verify "$next"; } 2> /dev/null || stop "There is not enough room for it in $folder."
  if [ -e "$app" ]; then mv "$app" "$last" || stop "The one in $folder cannot be replaced."; fi
  if ! mv "$next" "$app"; then
    if [ -e "$last" ]; then mv "$last" "$app"; fi
    stop "It cannot be put into $folder."
  fi
  rm -rf "$last"
  if [ $open = 1 ]; then open "$app"; fi
  echo "$green==> $name is ready.$plain You find it in $folder."
}

main "$@"
