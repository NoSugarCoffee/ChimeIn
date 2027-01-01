#include <stdint.h>
#include <stdbool.h>
#include <stddef.h>
int32_t remaining_seconds(double wall_age, double uptime_age);
bool candidate_allowed(const uint8_t *data, size_t count);
