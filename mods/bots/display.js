import { appHome, checking, layoutOptions, readTextFile, shared, setShared } from "herdr";
import { displayKey, displayValues } from "./preferences.js";

export function appearance() {
  const name = shared("layout");
  const options = layoutOptions();
  return displayValues(shared(displayKey), options, name === "bots-compact" || options.pod_row_height !== undefined);
}

// layoutOptions() only returns keys still declared in the layout. Import the
// removed keys once, without changing settings.json or other mods' preferences.
export function migrateDisplay(cx) {
  const name = shared("layout");
  if (checking() || shared(displayKey) != null || !["bots", "bots-compact"].includes(name)) return;
  cx.spawn(async () => {
    let layouts;
    try {
      layouts = JSON.parse((await readTextFile(appHome() + "/settings.json")) || "{}").layouts;
    } catch {
      return;
    }
    if (shared(displayKey) != null || name !== shared("layout")) return;
    const old = { ...layouts?.["bots-compact"], ...layouts?.[name] };
    const { height, github, automations, colors } = displayValues(null, old, false);
    setShared(displayKey, { height, github, automations, colors });
  });
}

export function setAppearance(key, value) {
  setShared(displayKey, { ...shared(displayKey), [key]: value });
}
