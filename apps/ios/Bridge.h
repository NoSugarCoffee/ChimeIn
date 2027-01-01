#include <stdint.h>
#include <stddef.h>
void launch_chimein(void);
void capture_state(int32_t state);
void captured(const float *data, size_t count);
#include "Keyboard/Policy.h"
size_t recognize_for_keyboard(const float *samples, size_t count, uint8_t *result, size_t capacity);
