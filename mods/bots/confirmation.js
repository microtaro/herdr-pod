export function cancelConfirmation(view) {
  const confirmation = view.confirm;
  if (!confirmation) return false;
  view.confirm = null;
  confirmation.onCancel?.();
  return true;
}

export function confirmationKey(view, event, cx) {
  if (event.keystroke !== "escape" || !view.confirm) return;
  cx.stop_propagation();
  if (event.is_held) return;
  view.cancelConfirmation(cx);
  cx.notify();
}
