use crate::types::{
    BIOME_MAX_HEIGHT, BIOME_MIN_HEIGHT, BIOME_NOISE_OP_SUBTRACT, BIOME_NOISE_TYPE_CELLULAR,
    BIOME_NOISE_TYPE_PERLIN, BiomeDefinition, BiomeGlobals, BiomeNoiseLayer, STRUCTURE_CELL_SIZE,
};

pub const FNL_NOISE_OPENSIMPLEX2: i32 = 0;
pub const FNL_NOISE_OPENSIMPLEX2S: i32 = 1;
pub const FNL_NOISE_CELLULAR: i32 = 2;
pub const FNL_NOISE_PERLIN: i32 = 3;

pub const FNL_FRACTAL_NONE: i32 = 0;

pub const FNL_CELLULAR_DISTANCE_EUCLIDEAN: i32 = 0;
pub const FNL_CELLULAR_DISTANCE_EUCLIDEANSQ: i32 = 1;
pub const FNL_CELLULAR_DISTANCE_MANHATTAN: i32 = 2;
pub const FNL_CELLULAR_DISTANCE_HYBRID: i32 = 3;

pub const FNL_CELLULAR_RETURN_TYPE_CELLVALUE: i32 = 0;
pub const FNL_CELLULAR_RETURN_TYPE_DISTANCE: i32 = 1;
pub const FNL_CELLULAR_RETURN_TYPE_DISTANCE2: i32 = 2;
pub const FNL_CELLULAR_RETURN_TYPE_DISTANCE2ADD: i32 = 3;
pub const FNL_CELLULAR_RETURN_TYPE_DISTANCE2SUB: i32 = 4;
pub const FNL_CELLULAR_RETURN_TYPE_DISTANCE2MUL: i32 = 5;
pub const FNL_CELLULAR_RETURN_TYPE_DISTANCE2DIV: i32 = 6;

const FNL_PRIME_X: i32 = 501_125_321;
const FNL_PRIME_Y: i32 = 1_136_930_381;
const FNL_HASH_MULTIPLIER: i32 = 0x27d4_eb2d;

const FNL_GRADIENTS_2D: [f32; 256] = [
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
];

const FNL_RAND_VECS_2D: [f32; 512] = [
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
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FnlState {
    pub seed: i32,
    pub frequency: f32,
    pub noise_type: i32,
    pub fractal_type: i32,
    pub octaves: i32,
    pub lacunarity: f32,
    pub gain: f32,
    pub weighted_strength: f32,
    pub ping_pong_strength: f32,
    pub cellular_distance_func: i32,
    pub cellular_return_type: i32,
    pub cellular_jitter_mod: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StructureCellCandidate {
    pub cell_hash: u32,
    pub roll_per_mille: u32,
    pub rotation_steps: u32,
    pub local_x: i32,
    pub local_z: i32,
}

pub fn fnl_create_state(seed: i32) -> FnlState {
    FnlState {
        seed,
        frequency: 0.01,
        noise_type: FNL_NOISE_OPENSIMPLEX2,
        fractal_type: FNL_FRACTAL_NONE,
        octaves: 3,
        lacunarity: 2.0,
        gain: 0.5,
        weighted_strength: 0.0,
        ping_pong_strength: 2.0,
        cellular_distance_func: FNL_CELLULAR_DISTANCE_EUCLIDEANSQ,
        cellular_return_type: FNL_CELLULAR_RETURN_TYPE_DISTANCE,
        cellular_jitter_mod: 1.0,
    }
}

pub fn fnl_get_noise_2d(noise_state: FnlState, coordinate_x: f32, coordinate_y: f32) -> f32 {
    let (transformed_x, transformed_y) =
        fnl_transform_noise_coordinate_2d(noise_state, coordinate_x, coordinate_y);
    fnl_gen_noise_single_2d(noise_state, noise_state.seed, transformed_x, transformed_y)
}

pub fn worldgen_column_cpu(
    globals: BiomeGlobals,
    biomes: &[BiomeDefinition],
    layers: &[BiomeNoiseLayer],
    world_x: i32,
    world_z: i32,
) -> (u32, u32) {
    let biome_count = (globals.num_biomas as usize).min(biomes.len());
    if biome_count == 0 {
        return (1, 0);
    }

    let mut sample_position = [
        world_x as f32 + globals.offset_mundial[0],
        world_z as f32 + globals.offset_mundial[1],
    ];

    let mut warp_x = fnl_create_state(biome_seed_warp_x(globals.semente) as i32);
    warp_x.noise_type = FNL_NOISE_OPENSIMPLEX2;
    let mut warp_z = fnl_create_state(biome_seed_warp_z(globals.semente) as i32);
    warp_z.noise_type = FNL_NOISE_OPENSIMPLEX2;
    let warp_offset_x =
        fnl_get_noise_2d(warp_x, sample_position[0], sample_position[1]) * globals.forca_distorcao;
    let warp_offset_z =
        fnl_get_noise_2d(warp_z, sample_position[0], sample_position[1]) * globals.forca_distorcao;
    sample_position[0] += warp_offset_x;
    sample_position[1] += warp_offset_z;

    let mut temperature_noise = fnl_create_state(biome_seed_temperature(globals.semente) as i32);
    temperature_noise.noise_type = FNL_NOISE_OPENSIMPLEX2;
    temperature_noise.frequency = globals.frequencia_temperatura;
    let mut humidity_noise = fnl_create_state(biome_seed_humidity(globals.semente) as i32);
    humidity_noise.noise_type = FNL_NOISE_OPENSIMPLEX2;
    humidity_noise.frequency = globals.frequencia_umidade;
    let climate = [
        fnl_get_noise_2d(temperature_noise, sample_position[0], sample_position[1]),
        fnl_get_noise_2d(humidity_noise, sample_position[0], sample_position[1]),
    ];

    let mut primary_biome: u32 = 0;
    let mut primary_distance: f32 = 1e30;
    for (index, biome) in biomes.iter().take(biome_count).enumerate() {
        let delta_temperature = climate[0] - biome.centro_climatico[0];
        let delta_humidity = climate[1] - biome.centro_climatico[1];
        let distance_to_biome =
            (delta_temperature * delta_temperature + delta_humidity * delta_humidity).sqrt();
        if distance_to_biome < primary_distance {
            primary_distance = distance_to_biome;
            primary_biome = index as u32;
        }
    }

    let mut height_accumulated: f32 = 0.0;
    let mut weight_accumulated: f32 = 0.0;
    for (index, biome) in biomes.iter().take(biome_count).enumerate() {
        let delta_temperature = climate[0] - biome.centro_climatico[0];
        let delta_humidity = climate[1] - biome.centro_climatico[1];
        let distance_to_biome =
            (delta_temperature * delta_temperature + delta_humidity * delta_humidity).sqrt();
        let blend_weight =
            smoothstep_transition(globals.limiar_transicao, distance_to_biome - primary_distance);
        if blend_weight > 0.0 {
            height_accumulated += blend_weight
                * biome_height(*biome, index as u32, globals.semente, sample_position, layers);
            weight_accumulated += blend_weight;
        }
    }

    let mut final_height = biome_height(
        biomes[primary_biome as usize],
        primary_biome,
        globals.semente,
        sample_position,
        layers,
    );
    if weight_accumulated > 0.0 {
        final_height = height_accumulated / weight_accumulated;
    }

    let clamped_height = (final_height + 0.5)
        .floor()
        .clamp(BIOME_MIN_HEIGHT, BIOME_MAX_HEIGHT);
    (clamped_height as u32, primary_biome)
}

pub fn structure_cell_candidate(seed: u32, cell_x: i32, cell_z: i32) -> StructureCellCandidate {
    let hash_x = wang_hash_u32(seed ^ (cell_x as u32).wrapping_mul(0x9E37_79B9));
    let hash_z = wang_hash_u32(hash_x ^ (cell_z as u32).wrapping_mul(0x85EB_CA6B));
    let cell_hash = wang_hash_u32(hash_z ^ 0x27D4_EB2D);
    let roll_hash = wang_hash_u32(cell_hash ^ 0x1656_67B1);
    let position_hash = wang_hash_u32(roll_hash ^ 0x045D_9F3B);
    let cell_size = STRUCTURE_CELL_SIZE as u32;
    StructureCellCandidate {
        cell_hash,
        roll_per_mille: roll_hash % 1000,
        rotation_steps: (cell_hash >> 16) & 3,
        local_x: (position_hash % cell_size) as i32,
        local_z: ((position_hash >> 8) % cell_size) as i32,
    }
}

pub fn structure_rotated_size(size: [u32; 3], rotation_steps: u32) -> [u32; 3] {
    match rotation_steps & 3 {
        1 | 3 => [size[2], size[1], size[0]],
        _ => size,
    }
}

pub fn structure_rotate_local_coordinate(
    coordinate: [u32; 3],
    size: [u32; 3],
    rotation_steps: u32,
) -> [u32; 3] {
    match rotation_steps & 3 {
        1 => [coordinate[2], coordinate[1], size[0] - 1 - coordinate[0]],
        2 => [
            size[0] - 1 - coordinate[0],
            coordinate[1],
            size[2] - 1 - coordinate[2],
        ],
        3 => [size[2] - 1 - coordinate[2], coordinate[1], coordinate[0]],
        _ => coordinate,
    }
}

fn fnl_fast_min(left_value: f32, right_value: f32) -> f32 {
    if left_value < right_value {
        left_value
    } else {
        right_value
    }
}

fn fnl_fast_max(left_value: f32, right_value: f32) -> f32 {
    if left_value > right_value {
        left_value
    } else {
        right_value
    }
}

fn fnl_fast_abs(value: f32) -> f32 {
    if value < 0.0 {
        -value
    } else {
        value
    }
}

fn fnl_fast_floor(value: f32) -> i32 {
    if value >= 0.0 {
        value as i32
    } else {
        (value as i32).wrapping_sub(1)
    }
}

fn fnl_fast_round(value: f32) -> i32 {
    if value >= 0.0 {
        (value + 0.5) as i32
    } else {
        (value - 0.5) as i32
    }
}

fn fnl_lerp(start_value: f32, end_value: f32, factor: f32) -> f32 {
    start_value + factor * (end_value - start_value)
}

fn fnl_interp_quintic(factor: f32) -> f32 {
    factor * factor * factor * (factor * (factor * 6.0 - 15.0) + 10.0)
}

fn fnl_hash_2d(seed: i32, primed_x: i32, primed_y: i32) -> i32 {
    let hash_value = seed ^ primed_x ^ primed_y;
    hash_value.wrapping_mul(FNL_HASH_MULTIPLIER)
}

fn fnl_grad_coord_2d(
    seed: i32,
    primed_x: i32,
    primed_y: i32,
    delta_x: f32,
    delta_y: f32,
) -> f32 {
    let mut hash_value = fnl_hash_2d(seed, primed_x, primed_y);
    hash_value ^= hash_value >> 15;
    hash_value &= 127 << 1;
    let index = hash_value as usize;
    delta_x * FNL_GRADIENTS_2D[index] + delta_y * FNL_GRADIENTS_2D[index | 1]
}

fn fnl_transform_noise_coordinate_2d(
    noise_state: FnlState,
    coordinate_x: f32,
    coordinate_y: f32,
) -> (f32, f32) {
    let mut scaled_x = coordinate_x * noise_state.frequency;
    let mut scaled_y = coordinate_y * noise_state.frequency;
    if noise_state.noise_type == FNL_NOISE_OPENSIMPLEX2
        || noise_state.noise_type == FNL_NOISE_OPENSIMPLEX2S
    {
        const SQRT3: f32 = 1.732_050_8;
        const SKEW_FACTOR: f32 = 0.5 * (SQRT3 - 1.0);
        let skew_offset = (scaled_x + scaled_y) * SKEW_FACTOR;
        scaled_x += skew_offset;
        scaled_y += skew_offset;
    }
    (scaled_x, scaled_y)
}

fn fnl_gen_noise_single_2d(
    noise_state: FnlState,
    seed: i32,
    coordinate_x: f32,
    coordinate_y: f32,
) -> f32 {
    match noise_state.noise_type {
        FNL_NOISE_OPENSIMPLEX2 => fnl_single_simplex_2d(seed, coordinate_x, coordinate_y),
        FNL_NOISE_CELLULAR => fnl_single_cellular_2d(noise_state, seed, coordinate_x, coordinate_y),
        FNL_NOISE_PERLIN => fnl_single_perlin_2d(seed, coordinate_x, coordinate_y),
        _ => 0.0,
    }
}

fn fnl_single_simplex_2d(seed: i32, coordinate_x: f32, coordinate_y: f32) -> f32 {
    const SQRT3: f32 = 1.732_050_8;
    const UNSKEW_FACTOR: f32 = (3.0 - SQRT3) / 6.0;

    let cell_x = fnl_fast_floor(coordinate_x);
    let cell_y = fnl_fast_floor(coordinate_y);
    let local_x = coordinate_x - cell_x as f32;
    let local_y = coordinate_y - cell_y as f32;

    let unskew_offset = (local_x + local_y) * UNSKEW_FACTOR;
    let delta_x0 = local_x - unskew_offset;
    let delta_y0 = local_y - unskew_offset;

    let primed_x = cell_x.wrapping_mul(FNL_PRIME_X);
    let primed_y = cell_y.wrapping_mul(FNL_PRIME_Y);

    let mut contribution_0: f32 = 0.0;
    let weight_a = 0.5 - delta_x0 * delta_x0 - delta_y0 * delta_y0;
    if weight_a > 0.0 {
        contribution_0 = (weight_a * weight_a)
            * (weight_a * weight_a)
            * fnl_grad_coord_2d(seed, primed_x, primed_y, delta_x0, delta_y0);
    }

    let one_minus_two_unskew = 1.0 - 2.0 * UNSKEW_FACTOR;
    let c_t_factor = 2.0 * one_minus_two_unskew * (1.0 / UNSKEW_FACTOR - 2.0);
    let c_const_offset = -2.0 * one_minus_two_unskew * one_minus_two_unskew;
    let weight_c = c_t_factor * unskew_offset + (c_const_offset + weight_a);
    let mut contribution_2: f32 = 0.0;
    if weight_c > 0.0 {
        let corner_offset_2 = 2.0 * UNSKEW_FACTOR - 1.0;
        let delta_x2 = delta_x0 + corner_offset_2;
        let delta_y2 = delta_y0 + corner_offset_2;
        contribution_2 = (weight_c * weight_c)
            * (weight_c * weight_c)
            * fnl_grad_coord_2d(
                seed,
                primed_x.wrapping_add(FNL_PRIME_X),
                primed_y.wrapping_add(FNL_PRIME_Y),
                delta_x2,
                delta_y2,
            );
    }

    let mut contribution_1: f32 = 0.0;
    if delta_y0 > delta_x0 {
        let delta_x1 = delta_x0 + UNSKEW_FACTOR;
        let delta_y1 = delta_y0 + (UNSKEW_FACTOR - 1.0);
        let weight_b = 0.5 - delta_x1 * delta_x1 - delta_y1 * delta_y1;
        if weight_b > 0.0 {
            contribution_1 = (weight_b * weight_b)
                * (weight_b * weight_b)
                * fnl_grad_coord_2d(
                    seed,
                    primed_x,
                    primed_y.wrapping_add(FNL_PRIME_Y),
                    delta_x1,
                    delta_y1,
                );
        }
    } else {
        let delta_x1 = delta_x0 + (UNSKEW_FACTOR - 1.0);
        let delta_y1 = delta_y0 + UNSKEW_FACTOR;
        let weight_b = 0.5 - delta_x1 * delta_x1 - delta_y1 * delta_y1;
        if weight_b > 0.0 {
            contribution_1 = (weight_b * weight_b)
                * (weight_b * weight_b)
                * fnl_grad_coord_2d(
                    seed,
                    primed_x.wrapping_add(FNL_PRIME_X),
                    primed_y,
                    delta_x1,
                    delta_y1,
                );
        }
    }

    (contribution_0 + contribution_1 + contribution_2) * 99.836_85
}

fn fnl_single_perlin_2d(seed: i32, coordinate_x: f32, coordinate_y: f32) -> f32 {
    let cell_x0 = fnl_fast_floor(coordinate_x);
    let cell_y0 = fnl_fast_floor(coordinate_y);

    let delta_x0 = coordinate_x - cell_x0 as f32;
    let delta_y0 = coordinate_y - cell_y0 as f32;
    let delta_x1 = delta_x0 - 1.0;
    let delta_y1 = delta_y0 - 1.0;

    let weight_x = fnl_interp_quintic(delta_x0);
    let weight_y = fnl_interp_quintic(delta_y0);

    let primed_x0 = cell_x0.wrapping_mul(FNL_PRIME_X);
    let primed_y0 = cell_y0.wrapping_mul(FNL_PRIME_Y);
    let primed_x1 = primed_x0.wrapping_add(FNL_PRIME_X);
    let primed_y1 = primed_y0.wrapping_add(FNL_PRIME_Y);

    let row_0 = fnl_lerp(
        fnl_grad_coord_2d(seed, primed_x0, primed_y0, delta_x0, delta_y0),
        fnl_grad_coord_2d(seed, primed_x1, primed_y0, delta_x1, delta_y0),
        weight_x,
    );
    let row_1 = fnl_lerp(
        fnl_grad_coord_2d(seed, primed_x0, primed_y1, delta_x0, delta_y1),
        fnl_grad_coord_2d(seed, primed_x1, primed_y1, delta_x1, delta_y1),
        weight_x,
    );

    fnl_lerp(row_0, row_1, weight_y) * 1.424_769_2
}

fn fnl_single_cellular_2d(
    noise_state: FnlState,
    seed: i32,
    coordinate_x: f32,
    coordinate_y: f32,
) -> f32 {
    let rounded_x = fnl_fast_round(coordinate_x);
    let rounded_y = fnl_fast_round(coordinate_y);

    let mut nearest_distance: f32 = 1e10;
    let mut second_distance: f32 = 1e10;
    let mut closest_hash: i32 = 0;

    let cellular_jitter = 0.437_015_95 * noise_state.cellular_jitter_mod;

    let mut primed_x = rounded_x.wrapping_sub(1).wrapping_mul(FNL_PRIME_X);
    let primed_y_base = rounded_y.wrapping_sub(1).wrapping_mul(FNL_PRIME_Y);

    match noise_state.cellular_distance_func {
        FNL_CELLULAR_DISTANCE_MANHATTAN => {
            for grid_x in (rounded_x - 1)..=(rounded_x + 1) {
                let mut primed_y = primed_y_base;
                for grid_y in (rounded_y - 1)..=(rounded_y + 1) {
                    let hash_value = fnl_hash_2d(seed, primed_x, primed_y);
                    let vector_index = (hash_value & (255 << 1)) as usize;
                    let vector_x =
                        (grid_x as f32 - coordinate_x) + FNL_RAND_VECS_2D[vector_index] * cellular_jitter;
                    let vector_y = (grid_y as f32 - coordinate_y)
                        + FNL_RAND_VECS_2D[vector_index | 1] * cellular_jitter;
                    let new_distance = fnl_fast_abs(vector_x) + fnl_fast_abs(vector_y);
                    second_distance =
                        fnl_fast_max(fnl_fast_min(second_distance, new_distance), nearest_distance);
                    if new_distance < nearest_distance {
                        nearest_distance = new_distance;
                        closest_hash = hash_value;
                    }
                    primed_y = primed_y.wrapping_add(FNL_PRIME_Y);
                }
                primed_x = primed_x.wrapping_add(FNL_PRIME_X);
            }
        }
        FNL_CELLULAR_DISTANCE_HYBRID => {
            for grid_x in (rounded_x - 1)..=(rounded_x + 1) {
                let mut primed_y = primed_y_base;
                for grid_y in (rounded_y - 1)..=(rounded_y + 1) {
                    let hash_value = fnl_hash_2d(seed, primed_x, primed_y);
                    let vector_index = (hash_value & (255 << 1)) as usize;
                    let vector_x =
                        (grid_x as f32 - coordinate_x) + FNL_RAND_VECS_2D[vector_index] * cellular_jitter;
                    let vector_y = (grid_y as f32 - coordinate_y)
                        + FNL_RAND_VECS_2D[vector_index | 1] * cellular_jitter;
                    let new_distance = (fnl_fast_abs(vector_x) + fnl_fast_abs(vector_y))
                        + (vector_x * vector_x + vector_y * vector_y);
                    second_distance =
                        fnl_fast_max(fnl_fast_min(second_distance, new_distance), nearest_distance);
                    if new_distance < nearest_distance {
                        nearest_distance = new_distance;
                        closest_hash = hash_value;
                    }
                    primed_y = primed_y.wrapping_add(FNL_PRIME_Y);
                }
                primed_x = primed_x.wrapping_add(FNL_PRIME_X);
            }
        }
        _ => {
            for grid_x in (rounded_x - 1)..=(rounded_x + 1) {
                let mut primed_y = primed_y_base;
                for grid_y in (rounded_y - 1)..=(rounded_y + 1) {
                    let hash_value = fnl_hash_2d(seed, primed_x, primed_y);
                    let vector_index = (hash_value & (255 << 1)) as usize;
                    let vector_x =
                        (grid_x as f32 - coordinate_x) + FNL_RAND_VECS_2D[vector_index] * cellular_jitter;
                    let vector_y = (grid_y as f32 - coordinate_y)
                        + FNL_RAND_VECS_2D[vector_index | 1] * cellular_jitter;
                    let new_distance = vector_x * vector_x + vector_y * vector_y;
                    second_distance =
                        fnl_fast_max(fnl_fast_min(second_distance, new_distance), nearest_distance);
                    if new_distance < nearest_distance {
                        nearest_distance = new_distance;
                        closest_hash = hash_value;
                    }
                    primed_y = primed_y.wrapping_add(FNL_PRIME_Y);
                }
                primed_x = primed_x.wrapping_add(FNL_PRIME_X);
            }
        }
    }

    if noise_state.cellular_distance_func == FNL_CELLULAR_DISTANCE_EUCLIDEAN
        && noise_state.cellular_return_type >= FNL_CELLULAR_RETURN_TYPE_DISTANCE
    {
        nearest_distance = nearest_distance.sqrt();
        if noise_state.cellular_return_type >= FNL_CELLULAR_RETURN_TYPE_DISTANCE2 {
            second_distance = second_distance.sqrt();
        }
    }

    match noise_state.cellular_return_type {
        FNL_CELLULAR_RETURN_TYPE_CELLVALUE => closest_hash as f32 * (1.0 / 2_147_483_648.0),
        FNL_CELLULAR_RETURN_TYPE_DISTANCE => nearest_distance - 1.0,
        FNL_CELLULAR_RETURN_TYPE_DISTANCE2 => second_distance - 1.0,
        FNL_CELLULAR_RETURN_TYPE_DISTANCE2ADD => (second_distance + nearest_distance) * 0.5 - 1.0,
        FNL_CELLULAR_RETURN_TYPE_DISTANCE2SUB => second_distance - nearest_distance - 1.0,
        FNL_CELLULAR_RETURN_TYPE_DISTANCE2MUL => second_distance * nearest_distance * 0.5 - 1.0,
        FNL_CELLULAR_RETURN_TYPE_DISTANCE2DIV => nearest_distance / second_distance - 1.0,
        _ => 0.0,
    }
}

fn biome_seed_warp_x(seed: u32) -> u32 {
    seed ^ 0x9E37_79B9
}

fn biome_seed_warp_z(seed: u32) -> u32 {
    seed ^ 0x85EB_CA6B
}

fn biome_seed_temperature(seed: u32) -> u32 {
    seed.wrapping_add(101)
}

fn biome_seed_humidity(seed: u32) -> u32 {
    seed.wrapping_add(202)
}

fn biome_seed_layer(seed: u32, biome_index: u32, layer_index: u32) -> u32 {
    seed ^ biome_index
        .wrapping_add(1)
        .wrapping_mul(0x27D4_EB2D)
        ^ layer_index
            .wrapping_add(1)
            .wrapping_mul(0x1656_67B1)
}

fn biome_noise_type(noise_type: u32) -> i32 {
    match noise_type {
        BIOME_NOISE_TYPE_PERLIN => FNL_NOISE_PERLIN,
        BIOME_NOISE_TYPE_CELLULAR => FNL_NOISE_CELLULAR,
        _ => FNL_NOISE_OPENSIMPLEX2,
    }
}

fn smoothstep_transition(threshold: f32, distance_delta: f32) -> f32 {
    if threshold <= 0.0 {
        return if distance_delta <= 0.0 { 1.0 } else { 0.0 };
    }
    let factor = ((distance_delta - threshold) / (0.0 - threshold)).clamp(0.0, 1.0);
    factor * factor * (3.0 - 2.0 * factor)
}

pub fn biome_height(
    definition: BiomeDefinition,
    biome_index: u32,
    seed: u32,
    sample_position: [f32; 2],
    layers: &[BiomeNoiseLayer],
) -> f32 {
    let mut height = definition.altura_base;
    for layer_offset in 0..definition.layer_count {
        let global_layer_index = definition.layer_start + layer_offset;
        if (global_layer_index as usize) >= layers.len() {
            continue;
        }
        let layer = layers[global_layer_index as usize];
        let mut noise_state =
            fnl_create_state(biome_seed_layer(seed, biome_index, global_layer_index) as i32);
        noise_state.noise_type = biome_noise_type(layer.tipo);
        noise_state.frequency = layer.frequencia;
        noise_state.octaves = layer.oitavas as i32;
        let noise_value =
            fnl_get_noise_2d(noise_state, sample_position[0], sample_position[1]) * layer.amplitude;
        if layer.operacao == BIOME_NOISE_OP_SUBTRACT {
            height -= noise_value;
        } else {
            height += noise_value;
        }
    }
    height
}

fn wang_hash_u32(value: u32) -> u32 {
    let mut mixed = (value ^ 61) ^ (value >> 16);
    mixed = mixed.wrapping_add(mixed << 3);
    mixed ^= mixed >> 4;
    mixed = mixed.wrapping_mul(0x27d4_eb2d);
    mixed ^= mixed >> 15;
    mixed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::decode_vpack;
    use std::path::Path;

    #[test]
    fn worldgen_column_and_structure_candidate_match_odin_bit_exact() {
        let pack_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bin/game.vpack");
        let raw_bytes = std::fs::read(&pack_path).expect("bin/game.vpack deve existir");
        let decoded = decode_vpack(&raw_bytes).expect("decode_vpack deve decodificar bin/game.vpack");

        let expected_columns: &[(i32, i32, u32, u32)] = &[
            (0, 0, 37, 2),
            (1, 1, 37, 2),
            (-1, -1, 36, 2),
            (16, -32, 35, 2),
            (-64, 48, 39, 4),
            (127, 255, 31, 0),
            (-512, -256, 34, 1),
            (1024, -777, 49, 2),
            (333, 999, 53, 2),
            (-1234, 567, 37, 4),
            (4096, 4096, 33, 4),
            (-4096, -4096, 34, 2),
            (7, -13, 37, 2),
            (89, 144, 31, 0),
            (-233, 377, 44, 2),
            (610, -987, 31, 3),
        ];

        for &(world_x, world_z, expected_height, expected_biome) in expected_columns {
            let (height, biome) = worldgen_column_cpu(
                decoded.biome_globals,
                &decoded.biome_definitions,
                &decoded.biome_noise_layers,
                world_x,
                world_z,
            );
            assert_eq!(
                (height, biome),
                (expected_height, expected_biome),
                "divergencia em ({world_x}, {world_z})"
            );
        }

        let expected_cells: &[(i32, i32, u32, u32, u32, i32, i32)] = &[
            (0, 0, 0x461B_5303, 7, 3, 4, 2),
            (1, -1, 0x0A82_4C48, 372, 2, 7, 8),
            (-2, 3, 0x80F2_DFEE, 334, 2, 14, 3),
            (15, 27, 0x4AD5_BA6D, 40, 1, 10, 1),
            (-64, -64, 0xB2F4_14C3, 455, 0, 11, 10),
            (100, -200, 0x85B5_F855, 123, 1, 1, 11),
            (-999, 555, 0xCEBE_334C, 137, 2, 14, 13),
            (2048, 4096, 0xA596_EFCA, 290, 2, 5, 8),
        ];

        for &(cell_x, cell_z, cell_hash, roll_per_mille, rotation_steps, local_x, local_z) in
            expected_cells
        {
            let candidate = structure_cell_candidate(decoded.biome_globals.semente, cell_x, cell_z);
            assert_eq!(
                candidate,
                StructureCellCandidate {
                    cell_hash,
                    roll_per_mille,
                    rotation_steps,
                    local_x,
                    local_z,
                },
                "divergencia em celula ({cell_x}, {cell_z})"
            );
        }
    }
}
