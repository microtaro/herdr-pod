const widths = { status: 14, action: 22 };

export function sidebarRowBody(container, label) {
  return container.flex_1().min_w(0).child(label.flex_1().min_w(0).overflow_hidden());
}

export function sidebarRowSlot(element, column, content) {
  element.w(widths[column]).flex_none().justify_center();
  return content ? element.child(content) : element;
}

export function sidebarRowAction(element) {
  return sidebarRowSlot(element.px(0), "action");
}

export function sidebarRowDot(element, color, hollow = false, size = 8) {
  element.size(size).flex_none().rounded_full();
  return hollow ? element.border_1().border_color(color) : element.bg(color);
}

export function sidebarChatLabel(label, depth, title, leading, time) {
  label.gap(2).pl(6 + 6 * Math.min(depth, 4));
  for (const element of leading) if (element) label.child(element);
  label.child(title.min_w(18));
  if (time) label.child(time.min_w(0).max_w(28).truncate());
  return label;
}

export function sidebarChatContent(container, label, ...marks) {
  sidebarRowBody(container.gap(2), label);
  for (const mark of marks) if (mark) container.child(mark.flex_none());
  return container;
}

export function sidebarChatLine(line, body, fold) {
  line.gap(1).w_full().child(body);
  if (fold) line.child(sidebarRowAction(fold));
  return line;
}
