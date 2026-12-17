# Steps 1, 2 and 4 of publish.md: pyecho staged, packed into a registry signed with the key the kernel holds, the registry named.
W=$TAJI_HOME/publish
mkdir -p "$W/pyecho" "$W/registry"
cp ../../../../plugins/pyecho/taji-plugin.toml ../../../../plugins/pyecho/pyecho.py "$W/pyecho/"
"$KERNEL" registry pack --registry "$W/registry" --key "$REGISTRY_KEY" --publisher "Me" "$W/pyecho"
curl -sf -o /dev/null -H "x-taji-token: $TOKEN" -H "content-type: application/json" -X POST "localhost:$PORT/verb/ui/settings/set" \
  --data-binary "{\"key\":\"taji.plugins.registry\",\"value\":\"file://$W/registry\"}"
