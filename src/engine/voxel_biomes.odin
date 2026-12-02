package engine

VoxelBiomes :: struct {
	loaded:  bool,
	globals: BiomeGlobals,
	biomes:  []BiomeDefinition,
	layers:  []BiomeNoiseLayer,
}

voxel_biomes: VoxelBiomes

biomes_destroy :: proc() {
	delete(voxel_biomes.biomes)
	delete(voxel_biomes.layers)
	voxel_biomes = {}
}
