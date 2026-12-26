// Thin C layer between the Rust port and Cubiomes.
// The static asserts pin every constant and layout the Rust side hardcodes.
#include <stddef.h>
#include <stdlib.h>
#include <string.h>

#include "../submodules/cubiomes/biomenoise.h"
#include "../submodules/cubiomes/finders.h"
#include "../submodules/cubiomes/generator.h"

_Static_assert(MC_1_3 == 6 && MC_1_9 == 12 && MC_1_13 == 16 && MC_1_16 == 20, "MCVersion");
_Static_assert(MC_1_18 == 22 && MC_1_19_2 == 23 && MC_1_19 == 24 && MC_1_20 == 25, "MCVersion");
_Static_assert(MC_1_21_1 == 26 && MC_1_21_3 == 27 && MC_1_21 == 28, "MCVersion");
_Static_assert(MC_1_0 == 3 && MC_1_16_1 == 19 && MC_1_17 == 21, "MCVersion");
_Static_assert(DIM_NETHER == -1 && DIM_OVERWORLD == 0, "Dimension");
_Static_assert(Desert_Pyramid == 1 && Jungle_Pyramid == 2 && Village == 5 && Shipwreck == 7, "StructureType");
_Static_assert(Ruined_Portal == 11 && Treasure == 14 && Fortress == 18 && Bastion == 19, "StructureType");
_Static_assert(plains == 1 && desert == 2 && taiga == 5 && swamp == 6 && snowy_tundra == 12, "BiomeID");
_Static_assert(jungle == 21 && savanna == 35 && deep_warm_ocean == 47 && deep_lukewarm_ocean == 48, "BiomeID");
_Static_assert(sizeof(Pos) == 8 && sizeof(Pos3) == 12, "Pos");
_Static_assert(sizeof(StrongholdIter) == 64 && offsetof(StrongholdIter, angle) == 32 && offsetof(StrongholdIter, mc) == 56, "StrongholdIter");

Generator* goats_gen_new(int mc) {
	Generator* g = malloc(sizeof(Generator));
	if (g) setupGenerator(g, mc, 0);
	return g;
}

void goats_gen_free(Generator* g) {
	free(g);
}

// Writes up to two blaze spawner positions and returns how many the fortress has.
int goats_fortress_spawners(int mc, uint64_t seed, int chunkX, int chunkZ, Pos3* out) {
	Piece pieces[300];
	int n = getFortressPieces(pieces, 300, mc, seed, chunkX, chunkZ);
	int count = 0;

	for (int i = 0; i < n; i++) {
		if (pieces[i].type == 5) {
			if (count < 2) out[count] = pieces[i].pos;
			count++;
		}
	}

	return count;
}

// Fills out with the biome ids of an sx by sz area, row by row. Returns 0 on success.
int goats_gen_biomes(const Generator* g, int* out, int scale, int x, int z, int sx, int sz, int y) {
	Range r = {scale, x, z, sx, sz, y, 1};
	int* cache = allocCache(g, r);
	if (!cache) return 1;

	int err = genBiomes(g, cache, r);
	if (!err) memcpy(out, cache, sizeof(int) * sx * sz);
	free(cache);

	return err;
}
