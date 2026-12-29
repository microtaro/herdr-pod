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
  return chatShortcuts.find(([chord]) => chord === key)?.[2];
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
