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
_Static_assert(Swamp_Hut == 3 && Igloo == 4 && Ocean_Ruin == 6 && Monument == 8 && Mansion == 9 && Outpost == 10, "StructureType");
_Static_assert(Ruined_Portal_N == 12 && Ancient_City == 13 && Trail_Ruins == 23 && Trial_Chambers == 24, "StructureType");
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

// The dimension a structure type generates in, or 99 when the version does not have it.
int goats_structure_dim(int type, int mc) {
	StructureConfig sconf;
	if (!getStructureConfig(type, mc, &sconf)) return 99;
	return sconf.dim;
}

static int floor_div(int a, int b) {
	return a / b - (a % b != 0 && (a ^ b) < 0);
}

static int structure_generates(Generator* g, int type, Pos pos) {
	if (!isViableStructurePos(type, g, pos.x, pos.z, 0)) return 0;
	if (g->mc >= MC_1_18 && g->dim == DIM_OVERWORLD && !isViableStructureTerrain(type, g, pos.x, pos.z)) return 0;
	return 1;
}

// Writes type, x, z of the structures of the given types whose position lies in the block
// rectangle [x0, x1) by [z0, z1), for the seed and dimension applied to the generator.
// Returns how many were written, at most max.
int goats_structures(Generator* g, int x0, int z0, int x1, int z1, const int* types, int ntypes, int* out, int max) {
	int count = 0;

	for (int t = 0; t < ntypes; t++) {
		StructureConfig sconf;
		if (!getStructureConfig(types[t], g->mc, &sconf) || sconf.dim != g->dim) continue;
		int size = sconf.regionSize * 16;

		for (int rz = floor_div(z0, size); rz <= floor_div(z1 - 1, size); rz++) {
			for (int rx = floor_div(x0, size); rx <= floor_div(x1 - 1, size); rx++) {
				Pos pos;
				if (!getStructurePos(types[t], g->mc, g->seed, rx, rz, &pos)) continue;
				if (pos.x < x0 || pos.x >= x1 || pos.z < z0 || pos.z >= z1) continue;
				if (!structure_generates(g, types[t], pos)) continue;
				// Since 1.18 a fortress generates only where the bastion of the same place does not.
				if (types[t] == Fortress && g->mc >= MC_1_18) {
					Pos bastion;
					if (getStructurePos(Bastion, g->mc, g->seed, rx, rz, &bastion) && structure_generates(g, Bastion, bastion)) continue;
				}
				if (count == max) return count;
				out[count * 3] = types[t];
				out[count * 3 + 1] = pos.x;
				out[count * 3 + 2] = pos.z;
				count++;
			}
		}
	}

	return count;
}

/* Template of the ruined portal starting at a block position, for the biome it stands in.
 * out: biome category of the portal type, giant, template number, rotation, cubiomes' mirror flag. */
int goats_portal_variant(int mc, uint64_t seed, int x, int z, int biome, int* out) {
    StructureVariant sv;
    if (!getVariant(&sv, Ruined_Portal, mc, seed, x, z, biome)) return 0;
    out[0] = sv.biome;
    out[1] = sv.giant;
    out[2] = sv.start;
    out[3] = sv.rotation;
    out[4] = sv.mirror;
    return 1;
}
