package vpack

import "core:math"

FNL_NOISE_OPENSIMPLEX2 :: i32(0)
FNL_NOISE_OPENSIMPLEX2S :: i32(1)
FNL_NOISE_CELLULAR :: i32(2)
FNL_NOISE_PERLIN :: i32(3)

FNL_FRACTAL_NONE :: i32(0)

FNL_CELLULAR_DISTANCE_EUCLIDEAN :: i32(0)
FNL_CELLULAR_DISTANCE_EUCLIDEANSQ :: i32(1)
FNL_CELLULAR_DISTANCE_MANHATTAN :: i32(2)
FNL_CELLULAR_DISTANCE_HYBRID :: i32(3)

FNL_CELLULAR_RETURN_TYPE_CELLVALUE :: i32(0)
FNL_CELLULAR_RETURN_TYPE_DISTANCE :: i32(1)
FNL_CELLULAR_RETURN_TYPE_DISTANCE2 :: i32(2)
FNL_CELLULAR_RETURN_TYPE_DISTANCE2ADD :: i32(3)
FNL_CELLULAR_RETURN_TYPE_DISTANCE2SUB :: i32(4)
FNL_CELLULAR_RETURN_TYPE_DISTANCE2MUL :: i32(5)
FNL_CELLULAR_RETURN_TYPE_DISTANCE2DIV :: i32(6)

FNL_PRIME_X :: i32(501125321)
FNL_PRIME_Y :: i32(1136930381)
FNL_HASH_MULTIPLIER :: i32(0x27d4eb2d)

@(rodata, private="file")
FNL_GRADIENTS_2D := [256]f32 {
	0.130526192220052, 0.99144486137381, 0.38268343236509, 0.923879532511287, 0.608761429008721, 0.793353340291235, 0.793353340291235, 0.608761429008721,
	0.923879532511287, 0.38268343236509, 0.99144486137381, 0.130526192220051, 0.99144486137381, -0.130526192220051, 0.923879532511287, -0.38268343236509,
	0.793353340291235, -0.60876142900872, 0.608761429008721, -0.793353340291235, 0.38268343236509, -0.923879532511287, 0.130526192220052, -0.99144486137381,
	-0.130526192220052, -0.99144486137381, -0.38268343236509, -0.923879532511287, -0.608761429008721, -0.793353340291235, -0.793353340291235, -0.608761429008721,
	-0.923879532511287, -0.38268343236509, -0.99144486137381, -0.130526192220052, -0.99144486137381, 0.130526192220051, -0.923879532511287, 0.38268343236509,
	-0.793353340291235, 0.608761429008721, -0.608761429008721, 0.793353340291235, -0.38268343236509, 0.923879532511287, -0.130526192220052, 0.99144486137381,
	0.130526192220052, 0.99144486137381, 0.38268343236509, 0.923879532511287, 0.608761429008721, 0.793353340291235, 0.793353340291235, 0.608761429008721,
	0.923879532511287, 0.38268343236509, 0.99144486137381, 0.130526192220051, 0.99144486137381, -0.130526192220051, 0.923879532511287, -0.38268343236509,
	0.793353340291235, -0.60876142900872, 0.608761429008721, -0.793353340291235, 0.38268343236509, -0.923879532511287, 0.130526192220052, -0.99144486137381,
	-0.130526192220052, -0.99144486137381, -0.38268343236509, -0.923879532511287, -0.608761429008721, -0.793353340291235, -0.793353340291235, -0.608761429008721,
	-0.923879532511287, -0.38268343236509, -0.99144486137381, -0.130526192220052, -0.99144486137381, 0.130526192220051, -0.923879532511287, 0.38268343236509,
	-0.793353340291235, 0.608761429008721, -0.608761429008721, 0.793353340291235, -0.38268343236509, 0.923879532511287, -0.130526192220052, 0.99144486137381,
	0.130526192220052, 0.99144486137381, 0.38268343236509, 0.923879532511287, 0.608761429008721, 0.793353340291235, 0.793353340291235, 0.608761429008721,
	0.923879532511287, 0.38268343236509, 0.99144486137381, 0.130526192220051, 0.99144486137381, -0.130526192220051, 0.923879532511287, -0.38268343236509,
	0.793353340291235, -0.60876142900872, 0.608761429008721, -0.793353340291235, 0.38268343236509, -0.923879532511287, 0.130526192220052, -0.99144486137381,
	-0.130526192220052, -0.99144486137381, -0.38268343236509, -0.923879532511287, -0.608761429008721, -0.793353340291235, -0.793353340291235, -0.608761429008721,
	-0.923879532511287, -0.38268343236509, -0.99144486137381, -0.130526192220052, -0.99144486137381, 0.130526192220051, -0.923879532511287, 0.38268343236509,
	-0.793353340291235, 0.608761429008721, -0.608761429008721, 0.793353340291235, -0.38268343236509, 0.923879532511287, -0.130526192220052, 0.99144486137381,
	0.130526192220052, 0.99144486137381, 0.38268343236509, 0.923879532511287, 0.608761429008721, 0.793353340291235, 0.793353340291235, 0.608761429008721,
	0.923879532511287, 0.38268343236509, 0.99144486137381, 0.130526192220051, 0.99144486137381, -0.130526192220051, 0.923879532511287, -0.38268343236509,
	0.793353340291235, -0.60876142900872, 0.608761429008721, -0.793353340291235, 0.38268343236509, -0.923879532511287, 0.130526192220052, -0.99144486137381,
	-0.130526192220052, -0.99144486137381, -0.38268343236509, -0.923879532511287, -0.608761429008721, -0.793353340291235, -0.793353340291235, -0.608761429008721,
	-0.923879532511287, -0.38268343236509, -0.99144486137381, -0.130526192220052, -0.99144486137381, 0.130526192220051, -0.923879532511287, 0.38268343236509,
	-0.793353340291235, 0.608761429008721, -0.608761429008721, 0.793353340291235, -0.38268343236509, 0.923879532511287, -0.130526192220052, 0.99144486137381,
	0.130526192220052, 0.99144486137381, 0.38268343236509, 0.923879532511287, 0.608761429008721, 0.793353340291235, 0.793353340291235, 0.608761429008721,
	0.923879532511287, 0.38268343236509, 0.99144486137381, 0.130526192220051, 0.99144486137381, -0.130526192220051, 0.923879532511287, -0.38268343236509,
	0.793353340291235, -0.60876142900872, 0.608761429008721, -0.793353340291235, 0.38268343236509, -0.923879532511287, 0.130526192220052, -0.99144486137381,
	-0.130526192220052, -0.99144486137381, -0.38268343236509, -0.923879532511287, -0.608761429008721, -0.793353340291235, -0.793353340291235, -0.608761429008721,
	-0.923879532511287, -0.38268343236509, -0.99144486137381, -0.130526192220052, -0.99144486137381, 0.130526192220051, -0.923879532511287, 0.38268343236509,
	-0.793353340291235, 0.608761429008721, -0.608761429008721, 0.793353340291235, -0.38268343236509, 0.923879532511287, -0.130526192220052, 0.99144486137381,
	0.38268343236509, 0.923879532511287, 0.923879532511287, 0.38268343236509, 0.923879532511287, -0.38268343236509, 0.38268343236509, -0.923879532511287,
	-0.38268343236509, -0.923879532511287, -0.923879532511287, -0.38268343236509, -0.923879532511287, 0.38268343236509, -0.38268343236509, 0.923879532511287,
}

@(rodata, private="file")
FNL_RAND_VECS_2D := [512]f32 {
	-0.2700222198, -0.9628540911, 0.3863092627, -0.9223693152, 0.04444859006, -0.999011673, -0.5992523158, -0.8005602176, -0.7819280288, 0.6233687174, 0.9464672271, 0.3227999196, -0.6514146797, -0.7587218957, 0.9378472289, 0.347048376,
	-0.8497875957, -0.5271252623, -0.879042592, 0.4767432447, -0.892300288, -0.4514423508, -0.379844434, -0.9250503802, -0.9951650832, 0.0982163789, 0.7724397808, -0.6350880136, 0.7573283322, -0.6530343002, -0.9928004525, -0.119780055,
	-0.0532665713, 0.9985803285, 0.9754253726, -0.2203300762, -0.7665018163, 0.6422421394, 0.991636706, 0.1290606184, -0.994696838, 0.1028503788, -0.5379205513, -0.84299554, 0.5022815471, -0.8647041387, 0.4559821461, -0.8899889226,
	-0.8659131224, -0.5001944266, 0.0879458407, -0.9961252577, -0.5051684983, 0.8630207346, 0.7753185226, -0.6315704146, -0.6921944612, 0.7217110418, -0.5191659449, -0.8546734591, 0.8978622882, -0.4402764035, -0.1706774107, 0.9853269617,
	-0.9353430106, -0.3537420705, -0.9992404798, 0.03896746794, -0.2882064021, -0.9575683108, -0.9663811329, 0.2571137995, -0.8759714238, -0.4823630009, -0.8303123018, -0.5572983775, 0.05110133755, -0.9986934731, -0.8558373281, -0.5172450752,
	0.09887025282, 0.9951003332, 0.9189016087, 0.3944867976, -0.2439375892, -0.9697909324, -0.8121409387, -0.5834613061, -0.9910431363, 0.1335421355, 0.8492423985, -0.5280031709, -0.9717838994, -0.2358729591, 0.9949457207, 0.1004142068,
	0.6241065508, -0.7813392434, 0.662910307, 0.7486988212, -0.7197418176, 0.6942418282, -0.8143370775, -0.5803922158, 0.104521054, -0.9945226741, -0.1065926113, -0.9943027784, 0.445799684, -0.8951327509, 0.105547406, 0.9944142724,
	-0.992790267, 0.1198644477, -0.8334366408, 0.552615025, 0.9115561563, -0.4111755999, 0.8285544909, -0.5599084351, 0.7217097654, -0.6921957921, 0.4940492677, -0.8694339084, -0.3652321272, -0.9309164803, -0.9696606758, 0.2444548501,
	0.08925509731, -0.996008799, 0.5354071276, -0.8445941083, -0.1053576186, 0.9944343981, -0.9890284586, 0.1477251101, 0.004856104961, 0.9999882091, 0.9885598478, 0.1508291331, 0.9286129562, -0.3710498316, -0.5832393863, -0.8123003252,
	0.3015207509, 0.9534596146, -0.9575110528, 0.2883965738, 0.9715802154, -0.2367105511, 0.229981792, 0.9731949318, 0.955763816, -0.2941352207, 0.740956116, 0.6715534485, -0.9971513787, -0.07542630764, 0.6905710663, -0.7232645452,
	-0.290713703, -0.9568100872, 0.5912777791, -0.8064679708, -0.9454592212, -0.325740481, 0.6664455681, 0.74555369, 0.6236134912, 0.7817328275, 0.9126993851, -0.4086316587, -0.8191762011, 0.5735419353, -0.8812745759, -0.4726046147,
	0.9953313627, 0.09651672651, 0.9855650846, -0.1692969699, -0.8495980887, 0.5274306472, 0.6174853946, -0.7865823463, 0.8508156371, 0.52546432, 0.9985032451, -0.05469249926, 0.1971371563, -0.9803759185, 0.6607855748, -0.7505747292,
	-0.03097494063, 0.9995201614, -0.6731660801, 0.739491331, -0.7195018362, -0.6944905383, 0.9727511689, 0.2318515979, 0.9997059088, -0.0242506907, 0.4421787429, -0.8969269532, 0.9981350961, -0.061043673, -0.9173660799, -0.3980445648,
	-0.8150056635, -0.5794529907, -0.8789331304, 0.4769450202, 0.0158605829, 0.999874213, -0.8095464474, 0.5870558317, -0.9165898907, -0.3998286786, -0.8023542565, 0.5968480938, -0.5176737917, 0.8555780767, -0.8154407307, -0.5788405779,
	0.4022010347, -0.9155513791, -0.9052556868, -0.4248672045, 0.7317445619, 0.6815789728, -0.5647632201, -0.8252529947, -0.8403276335, -0.5420788397, -0.9314281527, 0.363925262, 0.5238198472, 0.8518290719, 0.7432803869, -0.6689800195,
	-0.985371561, -0.1704197369, 0.4601468731, 0.88784281, 0.825855404, 0.5638819483, 0.6182366099, 0.7859920446, 0.8331502863, -0.553046653, 0.1500307506, 0.9886813308, -0.662330369, -0.7492119075, -0.668598664, 0.743623444,
	0.7025606278, 0.7116238924, -0.5419389763, -0.8404178401, -0.3388616456, 0.9408362159, 0.8331530315, 0.5530425174, -0.2989720662, -0.9542618632, 0.2638522993, 0.9645630949, 0.124108739, -0.9922686234, -0.7282649308, -0.6852956957,
	0.6962500149, 0.7177993569, -0.9183535368, 0.3957610156, -0.6326102274, -0.7744703352, -0.9331891859, -0.359385508, -0.1153779357, -0.9933216659, 0.9514974788, -0.3076565421, -0.08987977445, -0.9959526224, 0.6678496916, 0.7442961705,
	0.7952400393, -0.6062947138, -0.6462007402, -0.7631674805, -0.2733598753, 0.9619118351, 0.9669590226, -0.254931851, -0.9792894595, 0.2024651934, -0.5369502995, -0.8436138784, -0.270036471, -0.9628500944, -0.6400277131, 0.7683518247,
	-0.7854537493, -0.6189203566, 0.06005905383, -0.9981948257, -0.02455770378, 0.9996984141, -0.65983623, 0.751409442, -0.6253894466, -0.7803127835, -0.6210408851, -0.7837781695, 0.8348888491, 0.5504185768, -0.1592275245, 0.9872419133,
	0.8367622488, 0.5475663786, -0.8675753916, -0.4973056806, -0.2022662628, -0.9793305667, 0.9399189937, 0.3413975472, 0.9877404807, -0.1561049093, -0.9034455656, 0.4287028224, 0.1269804218, -0.9919052235, -0.3819600854, 0.924178821,
	0.9754625894, 0.2201652486, -0.3204015856, -0.9472818081, -0.9874760884, 0.1577687387, 0.02535348474, -0.9996785487, 0.4835130794, -0.8753371362, -0.2850799925, -0.9585037287, -0.06805516006, -0.99768156, -0.7885244045, -0.6150034663,
	0.3185392127, -0.9479096845, 0.8880043089, 0.4598351306, 0.6476921488, -0.7619021462, 0.9820241299, 0.1887554194, 0.9357275128, -0.3527237187, -0.8894895414, 0.4569555293, 0.7922791302, 0.6101588153, 0.7483818261, 0.6632681526,
	-0.7288929755, -0.6846276581, 0.8729032783, -0.4878932944, 0.8288345784, 0.5594937369, 0.08074567077, 0.9967347374, 0.9799148216, -0.1994165048, -0.580730673, -0.8140957471, -0.4700049791, -0.8826637636, 0.2409492979, 0.9705377045,
	0.9437816757, -0.3305694308, -0.8927998638, -0.4504535528, -0.8069622304, 0.5906030467, 0.06258973166, 0.9980393407, -0.9312597469, 0.3643559849, 0.5777449785, 0.8162173362, -0.3360095855, -0.941858566, 0.697932075, -0.7161639607,
	-0.002008157227, -0.9999979837, -0.1827294312, -0.9831632392, -0.6523911722, 0.7578824173, -0.4302626911, -0.9027037258, -0.9985126289, -0.05452091251, -0.01028102172, -0.9999471489, -0.4946071129, 0.8691166802, -0.2999350194, 0.9539596344,
	0.8165471961, 0.5772786819, 0.2697460475, 0.962931498, -0.7306287391, -0.6827749597, -0.7590952064, -0.6509796216, -0.907053853, 0.4210146171, -0.5104861064, -0.8598860013, 0.8613350597, 0.5080373165, 0.5007881595, -0.8655698812,
	-0.654158152, 0.7563577938, -0.8382755311, -0.545246856, 0.6940070834, 0.7199681717, 0.06950936031, 0.9975812994, 0.1702942185, -0.9853932612, 0.2695973274, 0.9629731466, 0.5519612192, -0.8338697815, 0.225657487, -0.9742067022,
	0.4215262855, -0.9068161835, 0.4881873305, -0.8727388672, -0.3683854996, -0.9296731273, -0.9825390578, 0.1860564427, 0.81256471, 0.5828709909, 0.3196460933, -0.9475370046, 0.9570913859, 0.2897862643, -0.6876655497, -0.7260276109,
	-0.9988770922, -0.047376731, -0.1250179027, 0.992154486, -0.8280133617, 0.560708367, 0.9324863769, -0.3612051451, 0.6394653183, 0.7688199442, -0.01623847064, -0.9998681473, -0.9955014666, -0.09474613458, -0.81453315, 0.580117012,
	0.4037327978, -0.9148769469, 0.9944263371, 0.1054336766, -0.1624711654, 0.9867132919, -0.9949487814, -0.100383875, -0.6995302564, 0.7146029809, 0.5263414922, -0.85027327, -0.5395221479, 0.841971408, 0.6579370318, 0.7530729462,
	0.01426758847, -0.9998982128, -0.6734383991, 0.7392433447, 0.639412098, -0.7688642071, 0.9211571421, 0.3891908523, -0.146637214, -0.9891903394, -0.782318098, 0.6228791163, -0.5039610839, -0.8637263605, -0.7743120191, -0.6328039957,
}

FnlState :: struct {
	seed:                   i32,
	frequency:              f32,
	noise_type:             i32,
	fractal_type:           i32,
	octaves:                i32,
	lacunarity:             f32,
	gain:                   f32,
	weighted_strength:      f32,
	ping_pong_strength:     f32,
	cellular_distance_func: i32,
	cellular_return_type:   i32,
	cellular_jitter_mod:    f32,
}

StructureCellCandidate :: struct {
	cell_hash:      u32,
	roll_per_mille: u32,
	rotation_steps: u32,
	local_x:        i32,
	local_z:        i32,
}

fnl_create_state :: proc "contextless" (seed: i32) -> FnlState {
	return FnlState {
		seed                   = seed,
		frequency              = f32(0.01),
		noise_type             = FNL_NOISE_OPENSIMPLEX2,
		fractal_type           = FNL_FRACTAL_NONE,
		octaves                = 3,
		lacunarity             = f32(2.0),
		gain                   = f32(0.5),
		weighted_strength      = f32(0.0),
		ping_pong_strength     = f32(2.0),
		cellular_distance_func = FNL_CELLULAR_DISTANCE_EUCLIDEANSQ,
		cellular_return_type   = FNL_CELLULAR_RETURN_TYPE_DISTANCE,
		cellular_jitter_mod    = f32(1.0),
	}
}

fnl_get_noise_2d :: proc "contextless" (noise_state: FnlState, coordinate_x: f32, coordinate_y: f32) -> f32 {
	transformed_x, transformed_y := fnl_transform_noise_coordinate_2d(noise_state, coordinate_x, coordinate_y)
	return fnl_gen_noise_single_2d(noise_state, noise_state.seed, transformed_x, transformed_y)
}

worldgen_column_cpu :: proc "contextless" (
	globals: BiomeGlobals,
	biomes: []BiomeDefinition,
	layers: []BiomeNoiseLayer,
	world_x: i32,
	world_z: i32,
) -> (height: u32, biome_index: u32) {
	biome_count := min(int(globals.num_biomas), len(biomes))
	if biome_count <= 0 {
		return 1, 0
	}

	sample_position := [2]f32 {
		f32(world_x) + globals.offset_mundial[0],
		f32(world_z) + globals.offset_mundial[1],
	}

	warp_x := fnl_create_state(i32(biome_seed_warp_x(globals.semente)))
	warp_x.noise_type = FNL_NOISE_OPENSIMPLEX2
	warp_z := fnl_create_state(i32(biome_seed_warp_z(globals.semente)))
	warp_z.noise_type = FNL_NOISE_OPENSIMPLEX2
	warp_offset_x := fnl_get_noise_2d(warp_x, sample_position[0], sample_position[1]) * globals.forca_distorcao
	warp_offset_z := fnl_get_noise_2d(warp_z, sample_position[0], sample_position[1]) * globals.forca_distorcao
	sample_position[0] += warp_offset_x
	sample_position[1] += warp_offset_z

	temperature_noise := fnl_create_state(i32(biome_seed_temperature(globals.semente)))
	temperature_noise.noise_type = FNL_NOISE_OPENSIMPLEX2
	temperature_noise.frequency = globals.frequencia_temperatura
	humidity_noise := fnl_create_state(i32(biome_seed_humidity(globals.semente)))
	humidity_noise.noise_type = FNL_NOISE_OPENSIMPLEX2
	humidity_noise.frequency = globals.frequencia_umidade
	climate := [2]f32 {
		fnl_get_noise_2d(temperature_noise, sample_position[0], sample_position[1]),
		fnl_get_noise_2d(humidity_noise, sample_position[0], sample_position[1]),
	}

	primary_biome: u32 = 0
	primary_distance := f32(1e30)
	for index in 0 ..< biome_count {
		delta_temperature := climate[0] - biomes[index].centro_climatico[0]
		delta_humidity := climate[1] - biomes[index].centro_climatico[1]
		distance_to_biome := math.sqrt(delta_temperature * delta_temperature + delta_humidity * delta_humidity)
		if distance_to_biome < primary_distance {
			primary_distance = distance_to_biome
			primary_biome = u32(index)
		}
	}

	height_accumulated := f32(0.0)
	weight_accumulated := f32(0.0)
	for index in 0 ..< biome_count {
		delta_temperature := climate[0] - biomes[index].centro_climatico[0]
		delta_humidity := climate[1] - biomes[index].centro_climatico[1]
		distance_to_biome := math.sqrt(delta_temperature * delta_temperature + delta_humidity * delta_humidity)
		blend_weight := smoothstep_transition(globals.limiar_transicao, distance_to_biome - primary_distance)
		if blend_weight > f32(0.0) {
			height_accumulated += blend_weight * biome_height(biomes[index], u32(index), globals.semente, sample_position, layers)
			weight_accumulated += blend_weight
		}
	}

	final_height := biome_height(biomes[primary_biome], primary_biome, globals.semente, sample_position, layers)
	if weight_accumulated > f32(0.0) {
		final_height = height_accumulated / weight_accumulated
	}

	clamped_height := clamp(math.floor(final_height + f32(0.5)), BIOME_MIN_HEIGHT, BIOME_MAX_HEIGHT)
	return u32(clamped_height), primary_biome
}

structure_cell_candidate :: proc "contextless" (seed: u32, cell_x: i32, cell_z: i32) -> StructureCellCandidate {
	hash_x := wang_hash_u32(seed ~ (u32(cell_x) * u32(0x9E3779B9)))
	hash_z := wang_hash_u32(hash_x ~ (u32(cell_z) * u32(0x85EBCA6B)))
	cell_hash := wang_hash_u32(hash_z ~ u32(0x27D4EB2D))
	roll_hash := wang_hash_u32(cell_hash ~ u32(0x165667B1))
	position_hash := wang_hash_u32(roll_hash ~ u32(0x45D9F3B))
	return StructureCellCandidate {
		cell_hash      = cell_hash,
		roll_per_mille = roll_hash % u32(1000),
		rotation_steps = (cell_hash >> 16) & u32(3),
		local_x        = i32(position_hash % u32(STRUCTURE_CELL_SIZE)),
		local_z        = i32((position_hash >> 8) % u32(STRUCTURE_CELL_SIZE)),
	}
}

structure_rotated_size :: proc "contextless" (size: [3]u32, rotation_steps: u32) -> [3]u32 {
	switch rotation_steps & u32(3) {
	case 1, 3:
		return [3]u32{size[2], size[1], size[0]}
	case:
		return size
	}
}

structure_rotate_local_coordinate :: proc "contextless" (coordinate: [3]u32, size: [3]u32, rotation_steps: u32) -> [3]u32 {
	switch rotation_steps & u32(3) {
	case 1:
		return [3]u32{coordinate[2], coordinate[1], size[0] - 1 - coordinate[0]}
	case 2:
		return [3]u32{size[0] - 1 - coordinate[0], coordinate[1], size[2] - 1 - coordinate[2]}
	case 3:
		return [3]u32{size[2] - 1 - coordinate[2], coordinate[1], coordinate[0]}
	case:
		return coordinate
	}
}

@(private="file")
fnl_fast_min :: proc "contextless" (left_value: f32, right_value: f32) -> f32 {
	return left_value if left_value < right_value else right_value
}

@(private="file")
fnl_fast_max :: proc "contextless" (left_value: f32, right_value: f32) -> f32 {
	return left_value if left_value > right_value else right_value
}

@(private="file")
fnl_fast_abs :: proc "contextless" (value: f32) -> f32 {
	return -value if value < f32(0.0) else value
}

@(private="file")
fnl_fast_floor :: proc "contextless" (value: f32) -> i32 {
	return i32(value) if value >= f32(0.0) else i32(value) - 1
}

@(private="file")
fnl_fast_round :: proc "contextless" (value: f32) -> i32 {
	return i32(value + f32(0.5)) if value >= f32(0.0) else i32(value - f32(0.5))
}

@(private="file")
fnl_lerp :: proc "contextless" (start_value: f32, end_value: f32, factor: f32) -> f32 {
	return start_value + factor * (end_value - start_value)
}

@(private="file")
fnl_interp_quintic :: proc "contextless" (factor: f32) -> f32 {
	return factor * factor * factor * (factor * (factor * f32(6.0) - f32(15.0)) + f32(10.0))
}

@(private="file")
fnl_hash_2d :: proc "contextless" (seed: i32, primed_x: i32, primed_y: i32) -> i32 {
	hash_value := seed ~ primed_x ~ primed_y
	hash_value *= FNL_HASH_MULTIPLIER
	return hash_value
}

@(private="file")
fnl_grad_coord_2d :: proc "contextless" (seed: i32, primed_x: i32, primed_y: i32, delta_x: f32, delta_y: f32) -> f32 {
	hash_value := fnl_hash_2d(seed, primed_x, primed_y)
	hash_value ~= hash_value >> 15
	hash_value &= 127 << 1
	return delta_x * FNL_GRADIENTS_2D[hash_value] + delta_y * FNL_GRADIENTS_2D[hash_value | 1]
}

@(private="file")
fnl_transform_noise_coordinate_2d :: proc "contextless" (noise_state: FnlState, coordinate_x: f32, coordinate_y: f32) -> (f32, f32) {
	scaled_x := coordinate_x * noise_state.frequency
	scaled_y := coordinate_y * noise_state.frequency
	if noise_state.noise_type == FNL_NOISE_OPENSIMPLEX2 || noise_state.noise_type == FNL_NOISE_OPENSIMPLEX2S {
		SQRT3 :: f32(1.7320508075688772935274463415059)
		SKEW_FACTOR :: f32(0.5) * (SQRT3 - f32(1.0))
		skew_offset := (scaled_x + scaled_y) * SKEW_FACTOR
		scaled_x += skew_offset
		scaled_y += skew_offset
	}
	return scaled_x, scaled_y
}

@(private="file")
fnl_gen_noise_single_2d :: proc "contextless" (noise_state: FnlState, seed: i32, coordinate_x: f32, coordinate_y: f32) -> f32 {
	switch noise_state.noise_type {
	case FNL_NOISE_OPENSIMPLEX2:
		return fnl_single_simplex_2d(seed, coordinate_x, coordinate_y)
	case FNL_NOISE_CELLULAR:
		return fnl_single_cellular_2d(noise_state, seed, coordinate_x, coordinate_y)
	case FNL_NOISE_PERLIN:
		return fnl_single_perlin_2d(seed, coordinate_x, coordinate_y)
	case:
		return f32(0.0)
	}
}

@(private="file")
fnl_single_simplex_2d :: proc "contextless" (seed: i32, coordinate_x: f32, coordinate_y: f32) -> f32 {
	SQRT3 :: f32(1.7320508075688772935274463415059)
	UNSKEW_FACTOR :: (f32(3.0) - SQRT3) / f32(6.0)

	cell_x := fnl_fast_floor(coordinate_x)
	cell_y := fnl_fast_floor(coordinate_y)
	local_x := coordinate_x - f32(cell_x)
	local_y := coordinate_y - f32(cell_y)

	unskew_offset := (local_x + local_y) * UNSKEW_FACTOR
	delta_x0 := local_x - unskew_offset
	delta_y0 := local_y - unskew_offset

	primed_x := cell_x * FNL_PRIME_X
	primed_y := cell_y * FNL_PRIME_Y

	contribution_0 := f32(0.0)
	weight_a := f32(0.5) - delta_x0 * delta_x0 - delta_y0 * delta_y0
	if weight_a > f32(0.0) {
		contribution_0 = (weight_a * weight_a) * (weight_a * weight_a) * fnl_grad_coord_2d(seed, primed_x, primed_y, delta_x0, delta_y0)
	}

	one_minus_two_unskew := f32(1.0) - f32(2.0) * UNSKEW_FACTOR
	c_t_factor := f32(2.0) * one_minus_two_unskew * (f32(1.0) / UNSKEW_FACTOR - f32(2.0))
	c_const_offset := f32(-2.0) * one_minus_two_unskew * one_minus_two_unskew
	weight_c := c_t_factor * unskew_offset + (c_const_offset + weight_a)
	contribution_2 := f32(0.0)
	if weight_c > f32(0.0) {
		corner_offset_2 := f32(2.0) * UNSKEW_FACTOR - f32(1.0)
		delta_x2 := delta_x0 + corner_offset_2
		delta_y2 := delta_y0 + corner_offset_2
		contribution_2 = (weight_c * weight_c) * (weight_c * weight_c) * fnl_grad_coord_2d(seed, primed_x + FNL_PRIME_X, primed_y + FNL_PRIME_Y, delta_x2, delta_y2)
	}

	contribution_1 := f32(0.0)
	if delta_y0 > delta_x0 {
		delta_x1 := delta_x0 + UNSKEW_FACTOR
		delta_y1 := delta_y0 + (UNSKEW_FACTOR - f32(1.0))
		weight_b := f32(0.5) - delta_x1 * delta_x1 - delta_y1 * delta_y1
		if weight_b > f32(0.0) {
			contribution_1 = (weight_b * weight_b) * (weight_b * weight_b) * fnl_grad_coord_2d(seed, primed_x, primed_y + FNL_PRIME_Y, delta_x1, delta_y1)
		}
	} else {
		delta_x1 := delta_x0 + (UNSKEW_FACTOR - f32(1.0))
		delta_y1 := delta_y0 + UNSKEW_FACTOR
		weight_b := f32(0.5) - delta_x1 * delta_x1 - delta_y1 * delta_y1
		if weight_b > f32(0.0) {
			contribution_1 = (weight_b * weight_b) * (weight_b * weight_b) * fnl_grad_coord_2d(seed, primed_x + FNL_PRIME_X, primed_y, delta_x1, delta_y1)
		}
	}

	return (contribution_0 + contribution_1 + contribution_2) * f32(99.83685446303647)
}

@(private="file")
fnl_single_perlin_2d :: proc "contextless" (seed: i32, coordinate_x: f32, coordinate_y: f32) -> f32 {
	cell_x0 := fnl_fast_floor(coordinate_x)
	cell_y0 := fnl_fast_floor(coordinate_y)

	delta_x0 := coordinate_x - f32(cell_x0)
	delta_y0 := coordinate_y - f32(cell_y0)
	delta_x1 := delta_x0 - f32(1.0)
	delta_y1 := delta_y0 - f32(1.0)

	weight_x := fnl_interp_quintic(delta_x0)
	weight_y := fnl_interp_quintic(delta_y0)

	primed_x0 := cell_x0 * FNL_PRIME_X
	primed_y0 := cell_y0 * FNL_PRIME_Y
	primed_x1 := primed_x0 + FNL_PRIME_X
	primed_y1 := primed_y0 + FNL_PRIME_Y

	row_0 := fnl_lerp(
		fnl_grad_coord_2d(seed, primed_x0, primed_y0, delta_x0, delta_y0),
		fnl_grad_coord_2d(seed, primed_x1, primed_y0, delta_x1, delta_y0),
		weight_x,
	)
	row_1 := fnl_lerp(
		fnl_grad_coord_2d(seed, primed_x0, primed_y1, delta_x0, delta_y1),
		fnl_grad_coord_2d(seed, primed_x1, primed_y1, delta_x1, delta_y1),
		weight_x,
	)

	return fnl_lerp(row_0, row_1, weight_y) * f32(1.4247691104677813)
}

@(private="file")
fnl_single_cellular_2d :: proc "contextless" (noise_state: FnlState, seed: i32, coordinate_x: f32, coordinate_y: f32) -> f32 {
	rounded_x := fnl_fast_round(coordinate_x)
	rounded_y := fnl_fast_round(coordinate_y)

	nearest_distance := f32(1e10)
	second_distance := f32(1e10)
	closest_hash: i32 = 0

	cellular_jitter := f32(0.43701595) * noise_state.cellular_jitter_mod

	primed_x := (rounded_x - 1) * FNL_PRIME_X
	primed_y_base := (rounded_y - 1) * FNL_PRIME_Y

	switch noise_state.cellular_distance_func {
	case FNL_CELLULAR_DISTANCE_MANHATTAN:
		for grid_x := rounded_x - 1; grid_x <= rounded_x + 1; grid_x += 1 {
			primed_y := primed_y_base
			for grid_y := rounded_y - 1; grid_y <= rounded_y + 1; grid_y += 1 {
				hash_value := fnl_hash_2d(seed, primed_x, primed_y)
				vector_index := hash_value & (255 << 1)
				vector_x := (f32(grid_x) - coordinate_x) + FNL_RAND_VECS_2D[vector_index] * cellular_jitter
				vector_y := (f32(grid_y) - coordinate_y) + FNL_RAND_VECS_2D[vector_index | 1] * cellular_jitter
				new_distance := fnl_fast_abs(vector_x) + fnl_fast_abs(vector_y)
				second_distance = fnl_fast_max(fnl_fast_min(second_distance, new_distance), nearest_distance)
				if new_distance < nearest_distance {
					nearest_distance = new_distance
					closest_hash = hash_value
				}
				primed_y += FNL_PRIME_Y
			}
			primed_x += FNL_PRIME_X
		}
	case FNL_CELLULAR_DISTANCE_HYBRID:
		for grid_x := rounded_x - 1; grid_x <= rounded_x + 1; grid_x += 1 {
			primed_y := primed_y_base
			for grid_y := rounded_y - 1; grid_y <= rounded_y + 1; grid_y += 1 {
				hash_value := fnl_hash_2d(seed, primed_x, primed_y)
				vector_index := hash_value & (255 << 1)
				vector_x := (f32(grid_x) - coordinate_x) + FNL_RAND_VECS_2D[vector_index] * cellular_jitter
				vector_y := (f32(grid_y) - coordinate_y) + FNL_RAND_VECS_2D[vector_index | 1] * cellular_jitter
				new_distance := (fnl_fast_abs(vector_x) + fnl_fast_abs(vector_y)) + (vector_x * vector_x + vector_y * vector_y)
				second_distance = fnl_fast_max(fnl_fast_min(second_distance, new_distance), nearest_distance)
				if new_distance < nearest_distance {
					nearest_distance = new_distance
					closest_hash = hash_value
				}
				primed_y += FNL_PRIME_Y
			}
			primed_x += FNL_PRIME_X
		}
	case:
		for grid_x := rounded_x - 1; grid_x <= rounded_x + 1; grid_x += 1 {
			primed_y := primed_y_base
			for grid_y := rounded_y - 1; grid_y <= rounded_y + 1; grid_y += 1 {
				hash_value := fnl_hash_2d(seed, primed_x, primed_y)
				vector_index := hash_value & (255 << 1)
				vector_x := (f32(grid_x) - coordinate_x) + FNL_RAND_VECS_2D[vector_index] * cellular_jitter
				vector_y := (f32(grid_y) - coordinate_y) + FNL_RAND_VECS_2D[vector_index | 1] * cellular_jitter
				new_distance := vector_x * vector_x + vector_y * vector_y
				second_distance = fnl_fast_max(fnl_fast_min(second_distance, new_distance), nearest_distance)
				if new_distance < nearest_distance {
					nearest_distance = new_distance
					closest_hash = hash_value
				}
				primed_y += FNL_PRIME_Y
			}
			primed_x += FNL_PRIME_X
		}
	}

	if noise_state.cellular_distance_func == FNL_CELLULAR_DISTANCE_EUCLIDEAN && noise_state.cellular_return_type >= FNL_CELLULAR_RETURN_TYPE_DISTANCE {
		nearest_distance = math.sqrt(nearest_distance)
		if noise_state.cellular_return_type >= FNL_CELLULAR_RETURN_TYPE_DISTANCE2 {
			second_distance = math.sqrt(second_distance)
		}
	}

	switch noise_state.cellular_return_type {
	case FNL_CELLULAR_RETURN_TYPE_CELLVALUE:
		return f32(closest_hash) * (f32(1.0) / f32(2147483648.0))
	case FNL_CELLULAR_RETURN_TYPE_DISTANCE:
		return nearest_distance - f32(1.0)
	case FNL_CELLULAR_RETURN_TYPE_DISTANCE2:
		return second_distance - f32(1.0)
	case FNL_CELLULAR_RETURN_TYPE_DISTANCE2ADD:
		return (second_distance + nearest_distance) * f32(0.5) - f32(1.0)
	case FNL_CELLULAR_RETURN_TYPE_DISTANCE2SUB:
		return second_distance - nearest_distance - f32(1.0)
	case FNL_CELLULAR_RETURN_TYPE_DISTANCE2MUL:
		return second_distance * nearest_distance * f32(0.5) - f32(1.0)
	case FNL_CELLULAR_RETURN_TYPE_DISTANCE2DIV:
		return nearest_distance / second_distance - f32(1.0)
	case:
		return f32(0.0)
	}
}

@(private="file")
biome_seed_warp_x :: proc "contextless" (seed: u32) -> u32 {
	return seed ~ u32(0x9E3779B9)
}

@(private="file")
biome_seed_warp_z :: proc "contextless" (seed: u32) -> u32 {
	return seed ~ u32(0x85EBCA6B)
}

@(private="file")
biome_seed_temperature :: proc "contextless" (seed: u32) -> u32 {
	return seed + u32(101)
}

@(private="file")
biome_seed_humidity :: proc "contextless" (seed: u32) -> u32 {
	return seed + u32(202)
}

@(private="file")
biome_seed_layer :: proc "contextless" (seed: u32, biome_index: u32, layer_index: u32) -> u32 {
	return seed ~ ((biome_index + 1) * u32(0x27D4EB2D)) ~ ((layer_index + 1) * u32(0x165667B1))
}

@(private="file")
biome_noise_type :: proc "contextless" (noise_type: u32) -> i32 {
	switch noise_type {
	case BIOME_NOISE_TYPE_PERLIN:
		return FNL_NOISE_PERLIN
	case BIOME_NOISE_TYPE_CELLULAR:
		return FNL_NOISE_CELLULAR
	case:
		return FNL_NOISE_OPENSIMPLEX2
	}
}

@(private="file")
smoothstep_transition :: proc "contextless" (threshold: f32, distance_delta: f32) -> f32 {
	if threshold <= f32(0.0) {
		return f32(1.0) if distance_delta <= f32(0.0) else f32(0.0)
	}
	factor := clamp((distance_delta - threshold) / (f32(0.0) - threshold), f32(0.0), f32(1.0))
	return factor * factor * (f32(3.0) - f32(2.0) * factor)
}

@(private="file")
biome_height :: proc "contextless" (
	definition: BiomeDefinition,
	biome_index: u32,
	seed: u32,
	sample_position: [2]f32,
	layers: []BiomeNoiseLayer,
) -> f32 {
	height := definition.altura_base
	for layer_offset in u32(0) ..< definition.layer_count {
		global_layer_index := definition.layer_start + layer_offset
		if int(global_layer_index) >= len(layers) {
			continue
		}
		layer := layers[global_layer_index]
		noise_state := fnl_create_state(i32(biome_seed_layer(seed, biome_index, global_layer_index)))
		noise_state.noise_type = biome_noise_type(layer.tipo)
		noise_state.frequency = layer.frequencia
		noise_state.octaves = i32(layer.oitavas)
		noise_value := fnl_get_noise_2d(noise_state, sample_position[0], sample_position[1]) * layer.amplitude
		height += -noise_value if layer.operacao == BIOME_NOISE_OP_SUBTRACT else noise_value
	}
	return height
}

@(private="file")
wang_hash_u32 :: proc "contextless" (value: u32) -> u32 {
	mixed := (value ~ u32(61)) ~ (value >> 16)
	mixed = mixed + (mixed << 3)
	mixed = mixed ~ (mixed >> 4)
	mixed = mixed * u32(0x27d4eb2d)
	mixed = mixed ~ (mixed >> 15)
	return mixed
}
