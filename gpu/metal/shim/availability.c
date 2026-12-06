// The platform's own availability check for CAMetalDisplayLink (LLP 1187 D7):
// a weak import of the class, bound by the loader only on a system that has it
// (macOS 14, iOS 17, tvOS 17). Compiled at the executor's admitted minimum.
#include <stdbool.h>

extern char OBJC_CLASS_$_CAMetalDisplayLink __attribute__((weak_import));
extern char OBJC_CLASS_$_CADisplayLink __attribute__((weak_import));

bool exact_gpu_metal_display_link_class(void) {
    return &OBJC_CLASS_$_CAMetalDisplayLink != 0;
}

bool exact_gpu_metal_ca_display_link_class(void) {
    return &OBJC_CLASS_$_CADisplayLink != 0;
}
