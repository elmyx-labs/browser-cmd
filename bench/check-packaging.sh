#!/bin/sh
# From the repository root, pass the directory of five release archives and SHA256SUMS.
# Install into fresh homes, without reaching GitHub, npm or a running browser.
set -eu
dist=$(cd "$1" && pwd)
root=$PWD
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
skill=skills/browser-cmd/SKILL.md
version=$(jq -er .version package.json)
mkdir -p "$tmp/bin" "$tmp/home/.claude" "$tmp/home/.codex" "$tmp/home/.hermes"

# Stand in for curl -fsSL -o FILE URL. Keep the installer's own digest check.
cat >"$tmp/bin/curl" <<'EOF'
#!/bin/sh
set -eu
cp "$DIST/${4##*/}" "$3"
EOF
chmod +x "$tmp/bin/curl"
install_local() {
	home=$1
	shift
	env -i PATH="$tmp/bin:$PATH" HOME="$home" DIST="$dist" sh install.sh "$@"
}
install_local "$tmp/home"
for dir in .claude .agents .hermes; do cmp "$skill" "$tmp/home/$dir/$skill"; done
mkdir -p "$tmp/bare/.claude"
install_local "$tmp/bare" --no-skills
test ! -e "$tmp/bare/.claude/$skill"
binary=$tmp/home/.local/bin/browser-cmd
cmp "$binary" "$tmp/bare/.local/bin/browser-cmd"

# Check the complete platform list, including the packages this host cannot run.
for archive in "$dist"/*.tar.gz; do
	name=${archive##*/}
	tar -xOzf "$archive" "${name%.tar.gz}/$skill" >"$tmp/skill"
	cmp "$skill" "$tmp/skill"
done
unzip -p "$dist/browser-cmd-x86_64-pc-windows-msvc.zip" "browser-cmd-x86_64-pc-windows-msvc/$skill" >"$tmp/skill"
cmp "$skill" "$tmp/skill"
./npm/platform-packages.sh "$dist" "$tmp/platform"
jq -s -e --slurpfile root package.json '
  all(.[]; .name == ("@elmyx-labs/browser-cmd-" + .os[0] + "-" + .cpu[0])) and
  (map({key: .name, value: .version}) | from_entries) == $root[0].optionalDependencies
' "$tmp"/platform/*/package.json
platform=$(node -p 'process.platform + "-" + process.arch')
npm_local() {
	env -i PATH="$PATH" HOME="$tmp/home" npm_config_userconfig="$tmp/npmrc" \
		npm_config_globalconfig="$tmp/globalrc" npm --offline --no-update-notifier --ignore-scripts --no-audit --no-fund "$@"
}
npm_local pack --pack-destination "$tmp" . "$tmp/platform/browser-cmd-$platform"
(
	cd "$tmp"
	echo '{}' > package.json
	npm_local install ./*.tgz
	cmp "$root/$skill" "node_modules/@elmyx-labs/browser-cmd/$skill"
	cmp "$binary" "node_modules/@elmyx-labs/browser-cmd-$platform/browser-cmd"
	export HOME="$tmp/home" BROWSER_CMD_NO_SPAWN=1
	unset BROWSER_CMD_JSON BROWSER_CMD_BRIEF
	installed=$(node_modules/.bin/browser-cmd --version)
	test "$installed" = "$("$binary" --version)"
	test "${installed%%+*}" = "browser-cmd $version"
	node_modules/.bin/browser-cmd text --help > npm-help
	"$binary" text --help > native-help
	cmp native-help npm-help
)
