#include <stdint.h>

#include "../util/filter.h"

int fortress_pos(int64_t lower48, SeedInfo* seed_info, int range, int allowed_quadrants, int mc_version);
int double_spawner(int64_t lower48, SeedInfo* seed_info, int mc_version);
int fortress_biome(int64_t seed, SeedInfo* seed_info, Generator* world_gen);
