// A bar deepens with its size, from the muted ink at the smallest to the renderer's colour at the peak.
fn shade(in: ShadeIn) -> vec4f {
  let rgb = mix(in.tokens.muted.rgb, in.base.rgb, 0.3 + 0.7 * in.t);
  return vec4f(rgb, in.base.a);
}
