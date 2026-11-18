const i=["ArrowLeft","ArrowUp","ArrowRight","ArrowDown"].indexOf(e.key);
if(i<0||e.defaultPrevented||e.shiftKey||e.altKey||e.metaKey||e.ctrlKey||e.isComposing||e.keyCode==229)return;
const n=e.target,s="[role=tablist]",p=n.closest?.(s),t="[role=tab]:is(button:enabled,a[href])";
if(!p||i%2!=(p.ariaOrientation=="vertical")||!n.matches(t+":focus")||n.isContentEditable)return;
