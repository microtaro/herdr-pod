import { backFromSnooze } from "./item-list.js";
import { CalendarState, Popup } from "gpui-base";
import { button, col, row, clip, small, fill, line, card, field } from "./ui.js";
import { dateTime, names } from "./model.js";
import {
  adjacentMenu,
  localTime,
  nearestSlot,
  snoozeOptions,
  snoozeRange,
  snoozeTime,
  timeSlots,
} from "./work-view.js";

export function statusControl(v, item, closed, change, submit) {
  const side = adjacentMenu(v);
  const state = v.picker === "state";
  const later = v.picker === "later" && !closed;
  const trigger = button(
    "change",
    names[item.state] + "  ▾",
    () => {
      v.picker = state || later ? "" : "state";
      v.editorFocus.focus();
    },
    "raised",
  );
  if (!state && !later) {
    const custom = !closed && ["customTime", "calendar"].includes(v.picker);
    return { trigger, panel: custom ? snoozeMenu(v, submit) : null };
  }
  if (later && !side) return { trigger, panel: snoozeMenu(v, submit) };
  const menu = card().gap(2).p(5);
  const leave = (hover, cx) => {
    if (!hover || v.picker !== "later") return;
    v.picker = "state";
    v.editorFocus.focus();
    cx.notify();
  };
  for (const key of ["planned", "working", "waiting", "needs_you", "done", "canceled"]) {
    const on = key === item.state;
    menu.child(
      button("status-" + key, names[key] + (on ? "  ✓" : ""), (cx) => {
        if (!on || key==="waiting") change(cx, key);
      })
        .py(4)
        .opacity(on && key!=="waiting" ? 0.55 : 1)
        .on_hover(leave),
    );
  }
  if (!closed) {
    const snoozed = item.snoozed > Date.now();
    const open = () => {
      if (v.picker !== "later") {
        v.snoozeOpened = Date.now();
        v.snoozeIndex = 0;
        v.picker = "later";
      }
      v.snoozeFocus.focus();
    };
    const label = snoozed ? dateTime(item.snoozed) + " までスヌーズ中  ›" : "◷  スヌーズ  ›";
    const buttonLater = button("snooze", clip(label), open, later ? "selected" : "quiet");
    if (side)
      buttonLater.on_hover((hover, c) => {
        if (hover && v.picker === "state") {
          open();
          c.notify();
        }
      });
    menu.child(line()).child(buttonLater);
    if (snoozed) menu.child(button("unsnooze", "スヌーズを解除", (cx) => submit(cx, null)).on_hover(leave));
  }
  menu.child(field(v.inputs.reason));
  if (!side) return { trigger, panel: menu };
  const content = row(0)
    .id("status-options")
    .items_end()
    .on_mouse_down_out((e, c) => {
      if (e.button === "left" && ["state", "later"].includes(v.picker)) {
        v.picker = "";
        c.notify();
      }
    });
  if (later) content.child(snoozeMenu(v, submit, true).w(222).shadow_lg());
  content.child(menu.w(224).shadow_lg());
  return { trigger: Popup.new("item-status", trigger).anchor("bottom_right").content(content), panel: null };
}

function openCalendar(v) {
  v.snoozeCalendar?.release();
  const calendar = (v.snoozeCalendar = CalendarState.new());
  const tomorrow = localTime(snoozeOptions()[1][1]).slice(0, 10);
  calendar.set_value(tomorrow);
  if (calendar.month() !== Number(tomorrow.slice(5, 7))) calendar.next_month();
  v.picker = "calendar";
  v.snoozeAt = "09:00";
  v.snoozeSlots = false;
}

export function snoozeMenu(v, submit, side = false) {
  const custom = v.picker === "customTime";
  const menu = card().gap(3).p(6);
  if (v.picker === "calendar") return calendarMenu(v, menu, submit)
    .track_focus(v.snoozeFocus).on_key_down((e,cx)=>{
      if (e.keystroke!=="escape" && e.keystroke!=="left") return;
      backFromSnooze(v,true);
      cx.stop_propagation();
      cx.notify();
    });
  const options = snoozeOptions(new Date(v.snoozeOpened ?? Date.now()), custom);
  const pick = (index, cx) => {
    if (index < options.length) return submit(cx, options[index][1]);
    if (custom) openCalendar(v);
    else {
      v.snoozeIndex = 0;
      v.snoozeOpened = Date.now();
      v.picker = "customTime";
    }
  };
  menu.track_focus(v.snoozeFocus).on_key_down((e, cx) => {
    const count = options.length + 1;
    if (e.keystroke === "left" || e.keystroke === "escape") {
      backFromSnooze(v,custom);
    } else if (e.keystroke === "up") v.snoozeIndex = (v.snoozeIndex + count - 1) % count;
    else if (e.keystroke === "down") v.snoozeIndex = (v.snoozeIndex + 1) % count;
    else if (e.keystroke === "enter") pick(v.snoozeIndex, cx);
    else return;
    cx.stop_propagation();
    cx.notify();
  });
  const highlight = (index) => (v.snoozeIndex === index ? "selected" : "quiet");
  if (!side)
    menu.child(
      button("back-status", custom ? "‹ スヌーズの終了日時" : v.itemMenu?.mode==="snooze" && !v.itemMenu.fromSelection ? "‹ 一覧" : "‹ 状態",
        () => backFromSnooze(v,custom)),
    );
  for (const [n, [label, at]] of options.entries())
    menu.child(
      button(
        "later-" + n,
        row()
          .flex_1()
          .child(clip(label))
          .child(small(dateTime(at))),
        (cx) => pick(n, cx),
        highlight(n),
      ),
    );
  return menu
    .child(line())
    .child(
      button(
        "pick-time",
        custom ? "日時を指定  ›" : "日時を選択…",
        (cx) => pick(options.length, cx),
        highlight(options.length),
      ),
    );
}

function calendarMenu(v, menu, submit) {
  const calendar = v.snoozeCalendar;
  const now = Date.now();
  const { first, last } = snoozeRange(now);
  const month = calendar.year() + "-" + String(calendar.month()).padStart(2, "0");
  const day = calendar.value() < first ? first : calendar.value();
  const slots = timeSlots(day, now);
  const time = nearestSlot(slots, v.snoozeAt);
  const selected = time && snoozeTime(day + " " + time, now);
  const back = month > first.slice(0, 7);
  const next = month < last.slice(0, 7);
  menu.child(
    row()
      .child(
        button("month-prev", "‹", () => {
          if (back) calendar.prev_month();
        }).opacity(back ? 1 : 0.4),
      )
      .child(fill())
      .child(calendar.year() + "年" + calendar.month() + "月")
      .child(fill())
      .child(
        button("month-next", "›", () => {
          if (next) calendar.next_month();
        }).opacity(next ? 1 : 0.4),
      ),
  );
  const weeks = calendar.month_days()[0];
  const weekdays = row(0);
  for (const date of weeks[0])
    weekdays.child(
      small("日月火水木金土"[new Date(date + "T12:00:00").getDay()])
        .flex_1()
        .text_center(),
    );
  menu.child(weekdays);
  for (const dates of weeks) {
    const week = row(0);
    for (const date of dates) {
      const enabled = first <= date && date <= last;
      week.child(
        button(
          "day-" + date,
          String(Number(date.slice(8))),
          () => {
            if (!enabled) return;
            calendar.set_value(date);
            v.snoozeSlots = false;
          },
          date === day ? "primary" : "quiet",
        )
          .flex_1()
          .px(0)
          .py(4)
          .justify_center()
          .opacity(!enabled ? 0.25 : date.startsWith(month) ? 1 : 0.62),
      );
    }
    menu.child(week);
  }
  menu.child(
    row()
      .child(clip(day))
      .child(
        button(
          "clock",
          (time || "―") + " ▾",
          () => {
            v.snoozeSlots = !v.snoozeSlots;
          },
          "raised",
        ),
      ),
  );
  if (v.snoozeSlots) {
    const times = col(1).id("snooze-slots").max_h(122).overflow_y_scrollbar();
    for (const value of slots)
      times.child(
        button(
          "time-" + value,
          value,
          () => {
            v.snoozeAt = value;
            v.snoozeSlots = false;
          },
          time === value ? "selected" : "quiet",
        ).py(3),
      );
    menu.child(times);
  }
  return menu.child(
    row()
      .child(
        button("back-custom", "戻る", () => {
          v.picker = "customTime";
        }),
      )
      .child(fill())
      .child(
        button(
          "confirm-time",
          "スヌーズ",
          (cx) => {
            const at = time && snoozeTime(day + " " + time);
            if (at) submit(cx, at);
          },
          "primary",
        ).opacity(selected ? 1 : 0.4),
      ),
  );
}
