function watchViewportPosture(changed) {
    const posture = navigator.devicePosture;
    const target = posture ?? matchMedia('(device-posture: folded)');
    const sample = () => posture?.type ?? (target.matches ? 'folded' : 'continuous');
    let current = sample();
    const refresh = () => {
        const next = sample();
        if (current === next) return false;
        current = next;
        return true;
    };
    const update = () => { if (refresh()) changed(); };
    target.addEventListener('change', update);
    return {read: () => current, refresh, close: () => target.removeEventListener('change', update)};
}
