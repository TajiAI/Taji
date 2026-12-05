// taji-gex.profile: a strike's bar deepens with its size, from the muted ink at the smallest to the renderer's own
// colour (up or down by the sign of its net) at the layer's peak, and fades toward the zero line.
fn shade(in: ShadeIn) -> vec4f {
  let rgb = mix(in.tokens.muted.rgb, in.base.rgb, 0.3 + 0.7 * in.t);
  let outward = select(1.0 - in.uv.x, in.uv.x, in.row.value >= 0.0);
  return vec4f(rgb, in.base.a * mix(0.45, 1.0, outward));
}
