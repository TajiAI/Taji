# The plugin, built by the harness from its `pack` line: what ships staged (its manifest, its process, the child's
# program at bin/scheduled-buy), packed into a registry signed with the key the kernel holds, and that registry named:
# only an installed package proposes.
set -eu
TARGET=$(cd strategy && cargo metadata --no-deps --format-version 1 | jq -r .target_directory)
W=$TAJI_HOME/publish
mkdir -p "$W/strategy/bin" "$W/registry"
cp strategy/taji-plugin.toml "$TARGET/debug/strategy" "$W/strategy/"
cp "$TARGET/debug/scheduled-buy" "$W/strategy/bin/"
"$KERNEL" registry pack --registry "$W/registry" --key "$REGISTRY_KEY" --publisher "Me" "$W/strategy"
curl -sf -o /dev/null -H "x-taji-token: $TOKEN" -H "content-type: application/json" -X POST "localhost:$PORT/verb/ui/settings/set" \
  --data-binary "{\"key\":\"taji.plugins.registry\",\"value\":\"file://$W/registry\"}"
