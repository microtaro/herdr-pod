// Presentation only. Positive counts come from the existing SpaceList Git watcher.
export function counts(git, color) {
  const output = [];
  if (git?.ahead > 0) output.push({
    direction: "up", count: git.ahead, ink: color ? "ansi2" : "foreground",
    hint: `追跡先にない手元のコミットが${git.ahead}件`,
  });
  if (git?.behind > 0) output.push({
    direction: "down", count: git.behind, ink: color ? "ansi1" : "foreground",
    hint: `手元にない追跡先のコミットが${git.behind}件`,
  });
  return output;
}

export function rowHeight(options) {
  const px = Number(options.pod_row_height);
  return [21, 23, 26, 30].includes(px) ? px : 23;
}

export function spaceLabel(name) {
  const emoji = name.match(/^(?:\p{Regional_Indicator}{2}|[0-9#*]\uFE0F?\u20E3|\p{Extended_Pictographic}\uFE0F?\p{Emoji_Modifier}?(?:\u200D\p{Extended_Pictographic}\uFE0F?\p{Emoji_Modifier}?)*)/u)?.[0];
  return { emoji, label: emoji ? name.slice(emoji.length).trimStart() : name };
}
