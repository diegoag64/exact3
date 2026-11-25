function watchViewportPosture(changed) {
    const posture = navigator.devicePosture;
    const target = posture ?? matchMedia('(device-posture: folded)');
    let current, dirty = true;
    const refresh = () => {
        current = posture?.type ?? (target.matches ? 'folded' : 'continuous');
        dirty = false;
    };
    const update = () => { dirty = true; changed(); };
    target.addEventListener('change', update);
    return {read: () => { if (dirty) refresh(); return current; }, refresh, close: () => target.removeEventListener('change', update)};
}
