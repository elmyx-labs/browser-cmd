#!/bin/sh
# Turns the release archives in DIST into one npm package per platform under OUT, each holding the
# binary alone: npm installs the one whose os and cpu match, and npm/browser-cmd.js runs it.
set -eu
dist=$1 out=$2
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml)

package() { # target, npm os, npm cpu
	name=browser-cmd-$2-$3
	mkdir -p "$out/$name"
	case $1 in
	*windows*) unzip -q -j "$dist/browser-cmd-$1.zip" "browser-cmd-$1/browser-cmd.exe" -d "$out/$name" ;;
	*) tar -xzf "$dist/browser-cmd-$1.tar.gz" -C "$out/$name" --strip-components=1 "browser-cmd-$1/browser-cmd" ;;
	esac
	cp LICENSE "$out/$name/"
	cat >"$out/$name/package.json" <<JSON
{
  "name": "@elmyx-labs/$name",
  "version": "$version",
  "description": "The browser-cmd binary for $2 $3; install @elmyx-labs/browser-cmd instead.",
  "license": "Apache-2.0",
  "repository": "github:elmyx-labs/browser-cmd",
  "os": ["$2"],
  "cpu": ["$3"],
  "publishConfig": { "access": "public" }
}
JSON
}

package aarch64-apple-darwin darwin arm64
package x86_64-apple-darwin darwin x64
package aarch64-unknown-linux-musl linux arm64
package x86_64-unknown-linux-musl linux x64
package x86_64-pc-windows-msvc win32 x64
