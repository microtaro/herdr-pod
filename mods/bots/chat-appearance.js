// One font and reading width for all conversations on this desktop.
export function chatAppearance(value = {}) {
  return {
    size: Number.isInteger(value?.size) ? Math.max(12, Math.min(28, value.size)) : 13,
    width: ["standard", "wide", "full"].includes(value?.width) ? value.width : "standard",
  };
}

export function chatLimit({ width }) {
  return width === "standard" ? 736 : width === "wide" ? 960 : null;
}

export const chatShortcuts = [
  ["ctrl-=", "pod_chat_larger", 1],
  ["ctrl-+", "pod_chat_larger", 1],
  ["ctrl--", "pod_chat_smaller", -1],
  ["ctrl-0", "pod_chat_reset", 0],
];

export const chatActions = new Map(chatShortcuts.map(([, action, step]) => [action, step]));

export function appearanceStep(key) {
  const normalized = key.replace(/^cmd-/, "ctrl-");
  if (["ctrl-shift-+","ctrl-shift-=","ctrl-numpadadd","ctrl-numpad_add","ctrl-add"].includes(normalized)) return 1;
  if (["ctrl-numpadsubtract","ctrl-numpad_subtract","ctrl-subtract"].includes(normalized)) return -1;
  return chatShortcuts.find(([chord]) => chord === normalized)?.[2];
}

export function composerLayout(width, member, busy) {
  const compact = width < (member ? 455 : 365);
  const moveTarget = width < 282 || (busy && width < 545);
  return {
    compact,
    more: member && compact,
    moveTarget,
    reserve: moveTarget ? 60 : member ? (compact ? 194 : 310) : 154,
  };
}

// Measure on the mounted controls. Keep their last natural widths while a
// narrow toolbar moves them to the menu, so it can restore them on resize.
export function toolbarLayout(width, measured, optional, fixed, active) {
  const sizes = { attach:30, permission:31, plan:64, goal:61, model:146, modelIcon:31, context:36,
    draft:15, send:32, more:30, ...measured };
  const controls = ["attach","permission",...optional];
  const hidden = new Set((fixed || []).filter((key)=>controls.includes(key) && key!==active));
  const required = compact => {
    const shown = controls.filter((key)=>!hidden.has(key));
    const extra = hidden.size || fixed ? sizes.more+3 : 0;
    return shown.reduce((sum,key)=>sum+sizes[key]+3,0) + sizes.send + 6 + extra +
      (compact ? sizes.modelIcon : sizes.model);
  };
  const compact = !!fixed || required(false)>width;
  if (compact) for (const key of ["context","draft","goal","plan","permission","attach"]) {
    if (required(true)<=width) break;
    if (key!==active && controls.includes(key)) hidden.add(key);
  }
  return { compact, hidden, wrap:required(compact)>width };
}

// Herdr gives every open overlay an id. A split pane inherits the window it came from.
export function chatSizeKey(view) {
  const id=view?.overlay || view?.sizeScope;
  return id ? "bots.chatSize:"+id : "bots.chatSize";
}
