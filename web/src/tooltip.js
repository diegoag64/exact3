{
  const root = document.currentScript.parentElement;
  let current, timer;
  const observer = new MutationObserver(() => {
    if (current && !valid(current)) dismiss();
  });
  function description(anchor) {
    for (const id of anchor?.getAttribute('aria-describedby')?.split(/\s+/) ?? []) {
      const tip = document.getElementById(id);
      if (tip?.matches('[role=tooltip][popover=manual]') && root.contains(tip)) return tip;
    }
  }
  function valid({anchor, tip, dialog}) {
    return root.contains(anchor) && description(anchor) === tip && anchor.getClientRects().length &&
      anchor.closest('dialog') === dialog && (!dialog || dialog.open && dialog.contains(tip));
  }
  function dismiss() {
    clearTimeout(timer);
    observer.disconnect();
    if (current?.tip.matches(':popover-open')) current.tip.hidePopover();
    current = undefined;
  }
  function arm(event, keyboard) {
    const anchor = event.target.closest?.('[aria-describedby]');
    if (!anchor || keyboard && !anchor.matches(':focus-visible')) return;
    if (current?.anchor === anchor && current.keyboard === keyboard) return;
    dismiss();
    const tip = description(anchor);
    if (!tip || typeof tip.showPopover !== 'function') return;
    const rect = anchor.getBoundingClientRect();
    const fraction = keyboard || !rect.width ? 0.5 : Math.min(1, Math.max(0, (event.clientX - rect.left) / rect.width));
    const entry = {anchor, tip, keyboard, dialog: anchor.closest('dialog')};
    current = entry;
    timer = setTimeout(() => {
      if (!valid(entry)) return dismiss();
      const rect = anchor.getBoundingClientRect();
      tip.showPopover();
      const size = tip.getBoundingClientRect();
      const viewport = window.visualViewport;
      const left = viewport?.offsetLeft ?? 0, top = viewport?.offsetTop ?? 0;
      const right = left + (viewport?.width ?? document.documentElement.clientWidth);
      const bottom = top + (viewport?.height ?? document.documentElement.clientHeight);
      const above = rect.top - size.height - 6;
      tip.style.left = Math.max(left, Math.min(right - size.width, rect.left + fraction * rect.width - size.width / 2)) + 'px';
      tip.style.top = Math.max(top, Math.min(bottom - size.height, above >= top ? above : rect.bottom + 6)) + 'px';
      observer.observe(root, {subtree: true, childList: true, attributes: true, attributeFilter: ['aria-describedby','id','open','popover','role','hidden']});
    }, keyboard ? 180 : 380);
  }
  function leave(event, keyboard) {
    if (current?.keyboard === keyboard && current.anchor.contains(event.target) &&
        !current.anchor.contains(event.relatedTarget instanceof Node ? event.relatedTarget : null)) dismiss();
  }
  root.addEventListener('pointerover', event => { if (event.pointerType !== 'touch') arm(event, false); });
  root.addEventListener('pointerout', event => leave(event, false));
  root.addEventListener('focusin', event => arm(event, true));
  root.addEventListener('focusout', event => leave(event, true));
  for (const type of ['pointerdown', 'pointercancel', 'scroll', 'close'])
    root.addEventListener(type, dismiss, true);
  root.addEventListener('keydown', event => {
    if (event.key !== 'Escape' || !current) return;
    if (current.tip.matches(':popover-open')) event.preventDefault();
    dismiss();
  }, true);
  for (const type of ['blur', 'resize', 'pagehide']) window.addEventListener(type, dismiss);
  window.addEventListener('scroll', dismiss);
}
