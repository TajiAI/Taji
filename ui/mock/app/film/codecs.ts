// The film's three encodes, shared by `post.ts` and `loop.ts`: each keyframes every 2 s; HEVC and AV1 are capped near 1.6 Mb/s,
// H.264 (the fallback, which smears a fast zoom at that rate) near `h264` Mb/s. At 1920×1200 and 120 fps H.264 needs level 5.2.

/** ffmpeg's output arguments writing `<stem>.mp4` (H.264), `.hevc.mp4` and `.av1.mp4` from the graph's `[h264]`, `[hevc]` and `[av1]`. */
export const encodes = (stem: string, h264 = 4) => [
  "-map", "[h264]", "-c:v", "libx264", "-preset", "slow", "-level", "5.2", "-crf", "22", "-maxrate", `${h264}M`, "-bufsize", `${2 * h264}M`, "-g", "240", "-movflags", "+faststart", `${stem}.mp4`,
  "-map", "[hevc]", "-c:v", "libx265", "-preset", "medium", "-tag:v", "hvc1", "-crf", "26", "-x265-params", "log-level=error:keyint=240:vbv-maxrate=1600:vbv-bufsize=3200", "-movflags", "+faststart", `${stem}.hevc.mp4`,
  "-map", "[av1]", "-c:v", "libsvtav1", "-preset", "6", "-crf", "34", "-g", "240", "-svtav1-params", "fast-decode=1:mbr=1600", "-movflags", "+faststart", `${stem}.av1.mp4`,
];
