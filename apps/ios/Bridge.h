#include <stdbool.h>

void launch_chimein(void);
bool control_available(void);
bool control_start(const char *activity_id, bool activity_active);
void control_finish(const char *activity_id, bool share);
