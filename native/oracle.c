// Test-only entry point into the original C filters, used to compare them with the Rust port.
#include <stdlib.h>
#include <string.h>

#include "../logic/logic.h"

static int put_list(int* out, int n, const Pos* list, int count) {
	out[n++] = count;
	for (int i = 0; i < count; i++) {
		out[n++] = list[i].x;
		out[n++] = list[i].z;
	}
	return n;
}

// Runs both filter stages on one seed. Returns 0 if the structure stage fails, 1 or 2 if the
// biome stage returns 0 or -1, and 3 if the seed passes; *written is then the length of out.
int goats_oracle(const char* code, int64_t seed, int* out, int* written) {
	static Filter filter;
	static Generator gen;
	static char* cached = NULL;

	if (!cached || strcmp(cached, code)) {
		free(cached);
		cached = strdup(code);
		char* copy = strdup(code);
		memset(&filter, 0, sizeof filter);
		parse_filter_code(&filter, copy);
		free(copy);
		setupGenerator(&gen, filter.mc_version, 0);
	}

	SeedInfo info;
	memset(&info, 0, sizeof info);
	*written = 0;

	if (structureFilterLogic(seed & 0xFFFFFFFFFFFFLL, &info, &filter) <= 0) return 0;

	int result = biomeFilterLogic(seed, &info, &filter, &gen);
	if (result < 0) return 2;
	if (result == 0) return 1;

	int n = 0;
	n = put_list(out, n, info.fortresses, info.fort_count);
	n = put_list(out, n, info.bastions, info.bast_count);
	n = put_list(out, n, info.villages, info.vill_count);
	n = put_list(out, n, info.jungle_temples, info.jt_count);
	n = put_list(out, n, &info.ruined_portal, info.rp_count);
	n = put_list(out, n, info.buried_treasures, info.bt_count);
	n = put_list(out, n, info.lava_pools, info.pool_count);
	n = put_list(out, n, info.shipwrecks, info.ship_count);
	n = put_list(out, n, info.magma_ravines, info.ravine_count);
	n = put_list(out, n, info.desert_temples, info.dt_count);

	if (filter.BURIED_TREASURE && filter.check_bt_loot) {
		out[n++] = info.bt_loot_iron;
		out[n++] = info.bt_loot_gold;
		out[n++] = info.bt_loot_tnt;
		out[n++] = info.bt_loot_emerald;
		out[n++] = info.bt_loot_diamond;
		out[n++] = info.bt_loot_food;
	}

	if (filter.SPAWN_POINT) {
		out[n++] = info.spawn_point.x;
		out[n++] = info.spawn_point.z;
	}

	*written = n;
	return 3;
}
