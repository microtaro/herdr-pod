// Shared by the two desktop mods. Execution switches never come from the UI store.
export const displayKey = "herdr-pod.display.v1";
export const heights = [21, 23, 26, 30];

export function displayValues(saved, previous, isCompact) {
  const get = (name, fallback) => typeof saved?.[name] === "boolean" ? saved[name] : fallback;
  const px = Number(saved?.height ?? previous?.pod_row_height);
  return {
    compact: get("compact", isCompact),
    height: heights.includes(px) ? px : 23,
    colors: get("colors", previous?.pod_git_colors !== false),
    bots: get("bots", true),
    github: get("github", previous?.pod_show_github !== false),
    automations: get("automations", previous?.pod_show_automations !== false),
  };
}
