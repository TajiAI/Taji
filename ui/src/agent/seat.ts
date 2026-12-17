// A side-effect module, not a call in `main.tsx`: the mock app imports it before its `install`, so the mock's seat wins.
import { openVoice } from "./voice";
import { seat } from "./voiceState";

seat(openVoice);
