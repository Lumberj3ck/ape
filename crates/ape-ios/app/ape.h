// What the part in Rust offers, see src/lib.rs.
#include <stdbool.h>
#include <stdint.h>

void ape_folders(const char *support, const char *caches);
void ape_moved(const char *old, const char *now);
void ape_start(const char *documents);
void ape_say(const char *what, const char *text, int32_t a, int32_t b, int32_t c, int32_t d);
void ape_touch(uint64_t id, int32_t phase, float x, float y);
void ape_edges(float left, float top, float right, float bottom, bool keyboard);
