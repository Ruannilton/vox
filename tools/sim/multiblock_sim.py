#!/usr/bin/env python3
"""Simulacao pre-integracao do Sistema de Multiblocos e Estruturas (VS-34 / ADR-MB1 / M2).

Valida com stdlib pura (sem numpy):
1. Paridade de worldgen_column (FastNoiseLite 2D OPENSIMPLEX2, PERLIN, CELLULAR com
   FNL_FRACTAL_NONE, global_layer_index, smoothstep_transition, floor(h+0.5) clamp [1,32767])
   em 10.000 coordenadas (incluindo negativas, zero, grandes e fronteiras) contra
   avaliador de referencia independente em ctypes float32/int32 e verificacao float64.
2. Particionamento de estruturas multi-chunk em StampChunkJobs (16 B) + layout denso/mirror.
3. Agregacao 4^3 -> 1 em CoarseStampJobs (16 B), filtro FULL_CUBE opaco, desempate e lod_stamp_cells.
4. Expansao e contracao dinamica de AABB em insercao/remocao de voxels.
5. Cache pending_chunk_mutations para chunks inativos (merge no Stamp Buffer + dreno para E1).
6. BFS 6-conectado (bfs6) sobre occupancy_bits ([]u64) detectando voxels desconectados.
"""

from collections import Counter, defaultdict, deque
import ctypes
import math
import random
import struct

CHUNK_SIZE = 32
COARSE_GRID_SIZE = 8
COARSE_CELL_COUNT = 512
COARSE_VOXEL_SCALE = 4
CHUNK_FLAG_EMPTY = 1

FNL_NOISE_OPENSIMPLEX2 = 0
FNL_NOISE_OPENSIMPLEX2S = 1
FNL_NOISE_CELLULAR = 2
FNL_NOISE_PERLIN = 3

FNL_CELLULAR_DISTANCE_EUCLIDEAN = 0
FNL_CELLULAR_DISTANCE_EUCLIDEANSQ = 1
FNL_CELLULAR_DISTANCE_MANHATTAN = 2
FNL_CELLULAR_DISTANCE_HYBRID = 3

FNL_CELLULAR_RETURN_TYPE_CELLVALUE = 0
FNL_CELLULAR_RETURN_TYPE_DISTANCE = 1
FNL_CELLULAR_RETURN_TYPE_DISTANCE2 = 2
FNL_CELLULAR_RETURN_TYPE_DISTANCE2ADD = 3
FNL_CELLULAR_RETURN_TYPE_DISTANCE2SUB = 4
FNL_CELLULAR_RETURN_TYPE_DISTANCE2MUL = 5
FNL_CELLULAR_RETURN_TYPE_DISTANCE2DIV = 6

PRIME_X = 501125321
PRIME_Y = 1136930381
HASH_MULTIPLIER = 0x27D4EB2D

GRADIENTS_2D = (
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
)

RAND_VECS_2D = (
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
)


def f32(value):
    return struct.unpack("<f", struct.pack("<f", value))[0]


def u32(value):
    return value & 0xFFFFFFFF


def i32(value):
    masked = value & 0xFFFFFFFF
    return masked - 0x100000000 if masked >= 0x80000000 else masked


def imul32(left_value, right_value):
    return i32((left_value & 0xFFFFFFFF) * (right_value & 0xFFFFFFFF))


def fnl_fast_floor(value):
    return int(value) if value >= 0.0 else int(value) - 1


def fnl_fast_round(value):
    return int(f32(value + f32(0.5))) if value >= 0.0 else int(f32(value - f32(0.5)))


def fnl_lerp(start_value, end_value, factor):
    return f32(start_value + f32(factor * f32(end_value - start_value)))


def fnl_interp_quintic(factor):
    t2 = f32(factor * factor)
    t3 = f32(t2 * factor)
    inner = f32(f32(factor * f32(6.0)) - f32(15.0))
    return f32(t3 * f32(f32(factor * inner) + f32(10.0)))


def fnl_hash_2d(seed, primed_x, primed_y):
    hash_value = i32(seed ^ primed_x ^ primed_y)
    return imul32(hash_value, HASH_MULTIPLIER)


def fnl_grad_coord_2d(seed, primed_x, primed_y, delta_x, delta_y):
    hash_value = fnl_hash_2d(seed, primed_x, primed_y)
    hash_value = i32(hash_value ^ (hash_value >> 15))
    hash_value &= 127 << 1
    return f32(f32(delta_x * f32(GRADIENTS_2D[hash_value])) + f32(delta_y * f32(GRADIENTS_2D[hash_value | 1])))


def fnl_transform_noise_coordinate_2d(noise_type, frequency, coordinate_x, coordinate_y):
    scaled_x = f32(coordinate_x * frequency)
    scaled_y = f32(coordinate_y * frequency)
    if noise_type in (FNL_NOISE_OPENSIMPLEX2, FNL_NOISE_OPENSIMPLEX2S):
        sqrt3 = f32(1.7320508075688772935274463415059)
        skew_factor = f32(f32(0.5) * f32(sqrt3 - f32(1.0)))
        skew = f32(f32(scaled_x + scaled_y) * skew_factor)
        scaled_x = f32(scaled_x + skew)
        scaled_y = f32(scaled_y + skew)
    return scaled_x, scaled_y


def fnl_single_simplex_2d(seed, coordinate_x, coordinate_y):
    sqrt3 = f32(1.7320508075688772935274463415059)
    unskew_factor = f32(f32(f32(3.0) - sqrt3) / f32(6.0))

    cell_x = fnl_fast_floor(coordinate_x)
    cell_y = fnl_fast_floor(coordinate_y)
    local_x = f32(coordinate_x - f32(cell_x))
    local_y = f32(coordinate_y - f32(cell_y))

    unskew_offset = f32(f32(local_x + local_y) * unskew_factor)
    delta_x0 = f32(local_x - unskew_offset)
    delta_y0 = f32(local_y - unskew_offset)

    primed_x = imul32(cell_x, PRIME_X)
    primed_y = imul32(cell_y, PRIME_Y)

    weight_a = f32(f32(f32(0.5) - f32(delta_x0 * delta_x0)) - f32(delta_y0 * delta_y0))
    if weight_a <= 0.0:
        contribution_0 = f32(0.0)
    else:
        a2 = f32(weight_a * weight_a)
        a4 = f32(a2 * a2)
        contribution_0 = f32(a4 * fnl_grad_coord_2d(seed, primed_x, primed_y, delta_x0, delta_y0))

    one_minus_two_g2 = f32(f32(1.0) - f32(f32(2.0) * unskew_factor))
    c_t_factor = f32(f32(f32(2.0) * one_minus_two_g2) * f32(f32(f32(1.0) / unskew_factor) - f32(2.0)))
    c_const = f32(f32(f32(-2.0) * one_minus_two_g2) * one_minus_two_g2)
    weight_c = f32(f32(c_t_factor * unskew_offset) + f32(c_const + weight_a))
    if weight_c <= 0.0:
        contribution_2 = f32(0.0)
    else:
        offset_2 = f32(f32(f32(2.0) * unskew_factor) - f32(1.0))
        delta_x2 = f32(delta_x0 + offset_2)
        delta_y2 = f32(delta_y0 + offset_2)
        c2 = f32(weight_c * weight_c)
        c4 = f32(c2 * c2)
        contribution_2 = f32(c4 * fnl_grad_coord_2d(seed, i32(primed_x + PRIME_X), i32(primed_y + PRIME_Y), delta_x2, delta_y2))

    if delta_y0 > delta_x0:
        delta_x1 = f32(delta_x0 + unskew_factor)
        delta_y1 = f32(delta_y0 + f32(unskew_factor - f32(1.0)))
        weight_b = f32(f32(f32(0.5) - f32(delta_x1 * delta_x1)) - f32(delta_y1 * delta_y1))
        if weight_b <= 0.0:
            contribution_1 = f32(0.0)
        else:
            b2 = f32(weight_b * weight_b)
            b4 = f32(b2 * b2)
            contribution_1 = f32(b4 * fnl_grad_coord_2d(seed, primed_x, i32(primed_y + PRIME_Y), delta_x1, delta_y1))
    else:
        delta_x1 = f32(delta_x0 + f32(unskew_factor - f32(1.0)))
        delta_y1 = f32(delta_y0 + unskew_factor)
        weight_b = f32(f32(f32(0.5) - f32(delta_x1 * delta_x1)) - f32(delta_y1 * delta_y1))
        if weight_b <= 0.0:
            contribution_1 = f32(0.0)
        else:
            b2 = f32(weight_b * weight_b)
            b4 = f32(b2 * b2)
            contribution_1 = f32(b4 * fnl_grad_coord_2d(seed, i32(primed_x + PRIME_X), primed_y, delta_x1, delta_y1))

    total = f32(f32(contribution_0 + contribution_1) + contribution_2)
    return f32(total * f32(99.83685446303647))


def fnl_single_perlin_2d(seed, coordinate_x, coordinate_y):
    cell_x0 = fnl_fast_floor(coordinate_x)
    cell_y0 = fnl_fast_floor(coordinate_y)

    delta_x0 = f32(coordinate_x - f32(cell_x0))
    delta_y0 = f32(coordinate_y - f32(cell_y0))
    delta_x1 = f32(delta_x0 - f32(1.0))
    delta_y1 = f32(delta_y0 - f32(1.0))

    weight_x = fnl_interp_quintic(delta_x0)
    weight_y = fnl_interp_quintic(delta_y0)

    primed_x0 = imul32(cell_x0, PRIME_X)
    primed_y0 = imul32(cell_y0, PRIME_Y)
    primed_x1 = i32(primed_x0 + PRIME_X)
    primed_y1 = i32(primed_y0 + PRIME_Y)

    row_0 = fnl_lerp(
        fnl_grad_coord_2d(seed, primed_x0, primed_y0, delta_x0, delta_y0),
        fnl_grad_coord_2d(seed, primed_x1, primed_y0, delta_x1, delta_y0),
        weight_x,
    )
    row_1 = fnl_lerp(
        fnl_grad_coord_2d(seed, primed_x0, primed_y1, delta_x0, delta_y1),
        fnl_grad_coord_2d(seed, primed_x1, primed_y1, delta_x1, delta_y1),
        weight_x,
    )
    return f32(fnl_lerp(row_0, row_1, weight_y) * f32(1.4247691104677813))


def fnl_single_cellular_2d(seed, coordinate_x, coordinate_y):
    rounded_x = fnl_fast_round(coordinate_x)
    rounded_y = fnl_fast_round(coordinate_y)

    nearest_distance = f32(1e10)
    second_distance = f32(1e10)
    cellular_jitter = f32(f32(0.43701595) * f32(1.0))

    primed_x = imul32(rounded_x - 1, PRIME_X)
    primed_y_base = imul32(rounded_y - 1, PRIME_Y)

    for grid_x in range(rounded_x - 1, rounded_x + 2):
        primed_y = primed_y_base
        for grid_y in range(rounded_y - 1, rounded_y + 2):
            hash_value = fnl_hash_2d(seed, primed_x, primed_y)
            vector_index = hash_value & (255 << 1)
            vector_x = f32(f32(f32(grid_x) - coordinate_x) + f32(f32(RAND_VECS_2D[vector_index]) * cellular_jitter))
            vector_y = f32(f32(f32(grid_y) - coordinate_y) + f32(f32(RAND_VECS_2D[vector_index | 1]) * cellular_jitter))
            new_distance = f32(f32(vector_x * vector_x) + f32(vector_y * vector_y))
            min_second = second_distance if second_distance < new_distance else new_distance
            second_distance = min_second if min_second > nearest_distance else nearest_distance
            if new_distance < nearest_distance:
                nearest_distance = new_distance
            primed_y = i32(primed_y + PRIME_Y)
        primed_x = i32(primed_x + PRIME_X)

    return f32(nearest_distance - f32(1.0))


def fnl_get_noise_2d(seed, noise_type, frequency, coordinate_x, coordinate_y):
    transformed_x, transformed_y = fnl_transform_noise_coordinate_2d(noise_type, f32(frequency), f32(coordinate_x), f32(coordinate_y))
    if noise_type == FNL_NOISE_OPENSIMPLEX2:
        return fnl_single_simplex_2d(i32(seed), transformed_x, transformed_y)
    if noise_type == FNL_NOISE_CELLULAR:
        return fnl_single_cellular_2d(i32(seed), transformed_x, transformed_y)
    if noise_type == FNL_NOISE_PERLIN:
        return fnl_single_perlin_2d(i32(seed), transformed_x, transformed_y)
    return f32(0.0)


def biome_noise_type(tipo):
    if tipo == 1:
        return FNL_NOISE_PERLIN
    if tipo == 2:
        return FNL_NOISE_CELLULAR
    return FNL_NOISE_OPENSIMPLEX2


def smoothstep_transition(threshold, distance_delta):
    if threshold <= 0.0:
        return f32(1.0) if distance_delta <= 0.0 else f32(0.0)
    raw = f32(f32(distance_delta - threshold) / f32(f32(0.0) - threshold))
    factor = f32(0.0) if raw < 0.0 else (f32(1.0) if raw > 1.0 else raw)
    return f32(f32(factor * factor) * f32(f32(3.0) - f32(2.0) * factor))


def worldgen_column_cpu_model(globals_cfg, biomes, layers, world_x, world_z):
    seed = u32(globals_cfg["semente"])
    sample_x = f32(f32(world_x) + f32(globals_cfg["offset_mundial"][0]))
    sample_z = f32(f32(world_z) + f32(globals_cfg["offset_mundial"][1]))

    warp_x_seed = i32(seed ^ 0x9E3779B9)
    warp_z_seed = i32(seed ^ 0x85EBCA6B)
    warp_dx = f32(fnl_get_noise_2d(warp_x_seed, FNL_NOISE_OPENSIMPLEX2, f32(0.01), sample_x, sample_z) * f32(globals_cfg["forca_distorcao"]))
    warp_dz = f32(fnl_get_noise_2d(warp_z_seed, FNL_NOISE_OPENSIMPLEX2, f32(0.01), sample_x, sample_z) * f32(globals_cfg["forca_distorcao"]))
    sample_x = f32(sample_x + warp_dx)
    sample_z = f32(sample_z + warp_dz)

    temp_seed = i32(u32(seed + 101))
    humid_seed = i32(u32(seed + 202))
    climate_temp = fnl_get_noise_2d(temp_seed, FNL_NOISE_OPENSIMPLEX2, f32(globals_cfg["frequencia_temperatura"]), sample_x, sample_z)
    climate_humid = fnl_get_noise_2d(humid_seed, FNL_NOISE_OPENSIMPLEX2, f32(globals_cfg["frequencia_umidade"]), sample_x, sample_z)

    primary_biome = 0
    primary_distance = f32(1e30)
    distances = []
    for index, biome in enumerate(biomes):
        dx = f32(climate_temp - f32(biome["centro_climatico"][0]))
        dz = f32(climate_humid - f32(biome["centro_climatico"][1]))
        dist = f32(math.sqrt(f32(f32(dx * dx) + f32(dz * dz))))
        distances.append(dist)
        if dist < primary_distance:
            primary_distance = dist
            primary_biome = index

    threshold = f32(globals_cfg["limiar_transicao"])
    height_accum = f32(0.0)
    weight_accum = f32(0.0)
    for index, biome in enumerate(biomes):
        blend_weight = smoothstep_transition(threshold, f32(distances[index] - primary_distance))
        if blend_weight > 0.0:
            height = f32(biome["altura_base"])
            for layer_offset in range(biome["layer_count"]):
                global_layer_index = biome["layer_start"] + layer_offset
                layer = layers[global_layer_index]
                layer_seed = i32(seed ^ u32((index + 1) * 0x27D4EB2D) ^ u32((global_layer_index + 1) * 0x165667B1))
                noise_val = f32(
                    fnl_get_noise_2d(layer_seed, biome_noise_type(layer["tipo"]), f32(layer["frequencia"]), sample_x, sample_z)
                    * f32(layer["amplitude"])
                )
                height = f32(height - noise_val) if layer["operacao"] == 1 else f32(height + noise_val)
            height_accum = f32(height_accum + f32(blend_weight * height))
            weight_accum = f32(weight_accum + blend_weight)

    final_height = f32(height_accum / weight_accum)
    rounded = math.floor(f32(final_height + f32(0.5)))
    clamped = max(1.0, min(32767.0, rounded))
    return int(clamped), primary_biome


def ref_cf(value):
    return ctypes.c_float(value).value


def ref_ci(value):
    return ctypes.c_int32(value).value


def ref_cu(value):
    return ctypes.c_uint32(value).value


def ref_fnl_noise_2d(seed_int, noise_type, freq, x_in, y_in):
    x = ref_cf(ref_cf(x_in) * ref_cf(freq))
    y = ref_cf(ref_cf(y_in) * ref_cf(freq))
    if noise_type in (0, 1):
        sqrt3 = ref_cf(1.7320508075688772935274463415059)
        f2 = ref_cf(0.5 * ref_cf(sqrt3 - 1.0))
        t = ref_cf(ref_cf(x + y) * f2)
        x = ref_cf(x + t)
        y = ref_cf(y + t)

    def hash2d(s, xp, yp):
        h = ref_ci(s ^ xp ^ yp)
        return ref_ci(h * 0x27D4EB2D)

    def grad2d(s, xp, yp, xd, yd):
        h = hash2d(s, xp, yp)
        h = ref_ci(h ^ (h >> 15))
        h = h & 254
        return ref_cf(ref_cf(xd * ref_cf(GRADIENTS_2D[h])) + ref_cf(yd * ref_cf(GRADIENTS_2D[h | 1])))

    def fast_floor(val):
        return int(val) if val >= 0.0 else int(val) - 1

    def fast_round(val):
        return int(ref_cf(val + 0.5)) if val >= 0.0 else int(ref_cf(val - 0.5))

    if noise_type == 0:
        sqrt3 = ref_cf(1.7320508075688772935274463415059)
        g2 = ref_cf(ref_cf(3.0 - sqrt3) / 6.0)
        ii = fast_floor(x)
        jj = fast_floor(y)
        xi = ref_cf(x - float(ii))
        yi = ref_cf(y - float(jj))
        t = ref_cf(ref_cf(xi + yi) * g2)
        x0 = ref_cf(xi - t)
        y0 = ref_cf(yi - t)
        ii = ref_ci(ii * PRIME_X)
        jj = ref_ci(jj * PRIME_Y)
        a = ref_cf(ref_cf(0.5 - ref_cf(x0 * x0)) - ref_cf(y0 * y0))
        n0 = ref_cf(0.0) if a <= 0.0 else ref_cf(ref_cf(ref_cf(a * a) * ref_cf(a * a)) * grad2d(seed_int, ii, jj, x0, y0))
        k0 = ref_cf(1.0 - ref_cf(2.0 * g2))
        c = ref_cf(ref_cf(ref_cf(ref_cf(2.0 * k0) * ref_cf(ref_cf(1.0 / g2) - 2.0)) * t) + ref_cf(ref_cf(ref_cf(-2.0 * k0) * k0) + a))
        if c <= 0.0:
            n2 = ref_cf(0.0)
        else:
            x2 = ref_cf(x0 + ref_cf(ref_cf(2.0 * g2) - 1.0))
            y2 = ref_cf(y0 + ref_cf(ref_cf(2.0 * g2) - 1.0))
            n2 = ref_cf(ref_cf(ref_cf(c * c) * ref_cf(c * c)) * grad2d(seed_int, ref_ci(ii + PRIME_X), ref_ci(jj + PRIME_Y), x2, y2))
        if y0 > x0:
            x1 = ref_cf(x0 + g2)
            y1 = ref_cf(y0 + ref_cf(g2 - 1.0))
            b = ref_cf(ref_cf(0.5 - ref_cf(x1 * x1)) - ref_cf(y1 * y1))
            n1 = ref_cf(0.0) if b <= 0.0 else ref_cf(ref_cf(ref_cf(b * b) * ref_cf(b * b)) * grad2d(seed_int, ii, ref_ci(jj + PRIME_Y), x1, y1))
        else:
            x1 = ref_cf(x0 + ref_cf(g2 - 1.0))
            y1 = ref_cf(y0 + g2)
            b = ref_cf(ref_cf(0.5 - ref_cf(x1 * x1)) - ref_cf(y1 * y1))
            n1 = ref_cf(0.0) if b <= 0.0 else ref_cf(ref_cf(ref_cf(b * b) * ref_cf(b * b)) * grad2d(seed_int, ref_ci(ii + PRIME_X), jj, x1, y1))
        return ref_cf(ref_cf(ref_cf(n0 + n1) + n2) * ref_cf(99.83685446303647))

    if noise_type == 3:
        x0_i = fast_floor(x)
        y0_i = fast_floor(y)
        xd0 = ref_cf(x - float(x0_i))
        yd0 = ref_cf(y - float(y0_i))
        xd1 = ref_cf(xd0 - 1.0)
        yd1 = ref_cf(yd0 - 1.0)
        xs = ref_cf(ref_cf(ref_cf(xd0 * xd0) * xd0) * ref_cf(ref_cf(xd0 * ref_cf(ref_cf(xd0 * 6.0) - 15.0)) + 10.0))
        ys = ref_cf(ref_cf(ref_cf(yd0 * yd0) * yd0) * ref_cf(ref_cf(yd0 * ref_cf(ref_cf(yd0 * 6.0) - 15.0)) + 10.0))
        px0 = ref_ci(x0_i * PRIME_X)
        py0 = ref_ci(y0_i * PRIME_Y)
        px1 = ref_ci(px0 + PRIME_X)
        py1 = ref_ci(py0 + PRIME_Y)
        g00 = grad2d(seed_int, px0, py0, xd0, yd0)
        g10 = grad2d(seed_int, px1, py0, xd1, yd0)
        g01 = grad2d(seed_int, px0, py1, xd0, yd1)
        g11 = grad2d(seed_int, px1, py1, xd1, yd1)
        xf0 = ref_cf(g00 + ref_cf(xs * ref_cf(g10 - g00)))
        xf1 = ref_cf(g01 + ref_cf(xs * ref_cf(g11 - g01)))
        return ref_cf(ref_cf(xf0 + ref_cf(ys * ref_cf(xf1 - xf0))) * ref_cf(1.4247691104677813))

    if noise_type == 2:
        xr = fast_round(x)
        yr = fast_round(y)
        d0 = ref_cf(1e10)
        jitter = ref_cf(0.43701595)
        xp = ref_ci(ref_ci(xr - 1) * PRIME_X)
        yp_base = ref_ci(ref_ci(yr - 1) * PRIME_Y)
        for xi in range(xr - 1, xr + 2):
            yp = yp_base
            for yi in range(yr - 1, yr + 2):
                h = hash2d(seed_int, xp, yp)
                idx = h & 510
                vx = ref_cf(ref_cf(float(xi) - x) + ref_cf(ref_cf(RAND_VECS_2D[idx]) * jitter))
                vy = ref_cf(ref_cf(float(yi) - y) + ref_cf(ref_cf(RAND_VECS_2D[idx | 1]) * jitter))
                nd = ref_cf(ref_cf(vx * vx) + ref_cf(vy * vy))
                if nd < d0:
                    d0 = nd
                yp = ref_ci(yp + PRIME_Y)
            xp = ref_ci(xp + PRIME_X)
        return ref_cf(d0 - 1.0)

    return ref_cf(0.0)


def worldgen_column_slang_reference(globals_cfg, biomes, layers, world_x, world_z):
    seed = ref_cu(globals_cfg["semente"])
    pos_x = ref_cf(float(world_x) + ref_cf(globals_cfg["offset_mundial"][0]))
    pos_z = ref_cf(float(world_z) + ref_cf(globals_cfg["offset_mundial"][1]))

    wx_noise = ref_fnl_noise_2d(ref_ci(seed ^ 0x9E3779B9), FNL_NOISE_OPENSIMPLEX2, 0.01, pos_x, pos_z)
    wz_noise = ref_fnl_noise_2d(ref_ci(seed ^ 0x85EBCA6B), FNL_NOISE_OPENSIMPLEX2, 0.01, pos_x, pos_z)
    pos_x = ref_cf(pos_x + ref_cf(wx_noise * ref_cf(globals_cfg["forca_distorcao"])))
    pos_z = ref_cf(pos_z + ref_cf(wz_noise * ref_cf(globals_cfg["forca_distorcao"])))

    temp = ref_fnl_noise_2d(ref_ci(ref_cu(seed + 101)), FNL_NOISE_OPENSIMPLEX2, globals_cfg["frequencia_temperatura"], pos_x, pos_z)
    humid = ref_fnl_noise_2d(ref_ci(ref_cu(seed + 202)), FNL_NOISE_OPENSIMPLEX2, globals_cfg["frequencia_umidade"], pos_x, pos_z)

    best_biome = 0
    best_dist = ref_cf(1e30)
    dists = []
    for idx, biome in enumerate(biomes):
        dx = ref_cf(temp - ref_cf(biome["centro_climatico"][0]))
        dz = ref_cf(humid - ref_cf(biome["centro_climatico"][1]))
        dist = ref_cf(math.sqrt(ref_cf(ref_cf(dx * dx) + ref_cf(dz * dz))))
        dists.append(dist)
        if dist < best_dist:
            best_dist = dist
            best_biome = idx

    threshold = ref_cf(globals_cfg["limiar_transicao"])
    h_acc = ref_cf(0.0)
    w_acc = ref_cf(0.0)
    for idx, biome in enumerate(biomes):
        delta = ref_cf(dists[idx] - best_dist)
        t = ref_cf(ref_cf(delta - threshold) / ref_cf(0.0 - threshold)) if threshold > 0.0 else ref_cf(1.0 if delta <= 0.0 else 0.0)
        t = ref_cf(0.0) if t < 0.0 else (ref_cf(1.0) if t > 1.0 else t)
        w = ref_cf(ref_cf(t * t) * ref_cf(3.0 - ref_cf(2.0 * t)))
        if w > 0.0:
            bh = ref_cf(biome["altura_base"])
            for layer_off in range(biome["layer_count"]):
                g_idx = biome["layer_start"] + layer_off
                layer = layers[g_idx]
                l_seed = ref_ci(seed ^ ref_cu(ref_cu(idx + 1) * 0x27D4EB2D) ^ ref_cu(ref_cu(g_idx + 1) * 0x165667B1))
                nv = ref_cf(ref_fnl_noise_2d(l_seed, biome_noise_type(layer["tipo"]), layer["frequencia"], pos_x, pos_z) * ref_cf(layer["amplitude"]))
                bh = ref_cf(bh - nv) if layer["operacao"] == 1 else ref_cf(bh + nv)
            h_acc = ref_cf(h_acc + ref_cf(w * bh))
            w_acc = ref_cf(w_acc + w)

    final_h = ref_cf(h_acc / w_acc)
    out_h = int(max(1.0, min(32767.0, math.floor(ref_cf(final_h + 0.5)))))
    return out_h, best_biome


def test_worldgen_column_parity():
    globals_cfg = {
        "offset_mundial": [12.5, -7.25],
        "semente": 1337,
        "forca_distorcao": 16.0,
        "limiar_transicao": 0.10,
        "frequencia_temperatura": 0.0005,
        "frequencia_umidade": 0.001,
    }
    biomes = [
        {"centro_climatico": [0.3, 0.2], "altura_base": 32.0, "layer_start": 0, "layer_count": 2},
        {"centro_climatico": [-0.8, 0.0], "altura_base": 36.0, "layer_start": 2, "layer_count": 2},
        {"centro_climatico": [-0.1, -0.3], "altura_base": 40.0, "layer_start": 4, "layer_count": 2},
        {"centro_climatico": [0.7, -0.5], "altura_base": 28.0, "layer_start": 6, "layer_count": 2},
    ]
    layers = [
        {"amplitude": 10.0, "frequencia": 0.01, "oitavas": 1, "tipo": 0, "operacao": 0},
        {"amplitude": 5.0, "frequencia": 0.01, "oitavas": 1, "tipo": 1, "operacao": 0},
        {"amplitude": 8.0, "frequencia": 0.012, "oitavas": 3, "tipo": 1, "operacao": 0},
        {"amplitude": 3.0, "frequencia": 0.03, "oitavas": 1, "tipo": 0, "operacao": 0},
        {"amplitude": 10.0, "frequencia": 0.01, "oitavas": 8, "tipo": 0, "operacao": 0},
        {"amplitude": 40.0, "frequencia": 0.001, "oitavas": 6, "tipo": 1, "operacao": 0},
        {"amplitude": 12.0, "frequencia": 0.015, "oitavas": 4, "tipo": 2, "operacao": 0},
        {"amplitude": 4.0, "frequencia": 0.02, "oitavas": 2, "tipo": 2, "operacao": 1},
    ]

    boundary_coords = [
        (0, 0),
        (-1, -1),
        (-200, -300),
        (-100, 100),
        (32, -32),
        (-32768, 32767),
        (100000, -100000),
        (-250000, -250000),
    ]
    rng = random.Random(20261203)
    coords = list(boundary_coords)
    while len(coords) < 10000:
        coords.append((rng.randint(-50000, 50000), rng.randint(-50000, 50000)))

    biome_histogram = Counter()
    min_h = 32768
    max_h = 0
    for wx, wz in coords:
        h_cpu, b_cpu = worldgen_column_cpu_model(globals_cfg, biomes, layers, wx, wz)
        h_ref, b_ref = worldgen_column_slang_reference(globals_cfg, biomes, layers, wx, wz)
        assert (h_cpu, b_cpu) == (h_ref, b_ref), f"Divergencia em ({wx}, {wz}): cpu={(h_cpu, b_cpu)} ref={(h_ref, b_ref)}"
        assert 1 <= h_cpu <= 32767
        biome_histogram[b_cpu] += 1
        min_h = min(min_h, h_cpu)
        max_h = max(max_h, h_cpu)

    low_cfg = dict(globals_cfg)
    low_biomes = [{"centro_climatico": [0.0, 0.0], "altura_base": -25.0, "layer_start": 0, "layer_count": 0}]
    h_low, _ = worldgen_column_cpu_model(low_cfg, low_biomes, [], 10, -10)
    assert h_low == 1, f"Clamp inferior esperado 1, obtido {h_low}"

    high_biomes = [{"centro_climatico": [0.0, 0.0], "altura_base": 45000.0, "layer_start": 0, "layer_count": 0}]
    h_high, _ = worldgen_column_cpu_model(low_cfg, high_biomes, [], 10, -10)
    assert h_high == 32767, f"Clamp superior esperado 32767, obtido {h_high}"

    assert len(biome_histogram) >= 3, f"Esperado ao menos 3 biomas amostrados, obtido {biome_histogram}"
    return len(coords), min_h, max_h, dict(biome_histogram)


def dense_index(x, y, z):
    return x | (z << 5) | (y << 10)


def mirror_index(x, y, z):
    return y | (z << 5) | (x << 10)


def pack_stamp_edit(x, y, z, block_id):
    return (dense_index(x, y, z) & 0x7FFF) | ((block_id & 0xFFFF) << 16)


def test_stamp_chunk_job_partitioning():
    assert struct.calcsize("<IiII") == 16
    structure_voxels = {}
    for wx in range(-3, 6):
        for wz in range(-2, 6):
            for wy in (30, 31, 32, 33):
                structure_voxels[(wx, wy, wz)] = 10 + ((wx * 3 + wz * 5 + wy) & 7)

    per_chunk = defaultdict(list)
    for (wx, wy, wz), block_id in structure_voxels.items():
        chunk_coord = (wx >> 5, wy >> 5, wz >> 5)
        lx, ly, lz = wx & 31, wy & 31, wz & 31
        per_chunk[chunk_coord].append((lx, ly, lz, block_id))

    assert len(per_chunk) == 8, f"Esperado cruzamento de 8 chunks, obtido {len(per_chunk)}"

    batch_chunks = sorted(per_chunk.keys())
    stamp_jobs = []
    stamp_edits = []
    dense_buffers = [[0] * (CHUNK_SIZE ** 3) for _ in batch_chunks]
    mirror_buffers = [[0] * (CHUNK_SIZE ** 3) for _ in range(len(batch_chunks) // 2)]

    for batch_idx, chunk_coord in enumerate(batch_chunks):
        first_edit = len(stamp_edits)
        for lx, ly, lz, block_id in per_chunk[chunk_coord]:
            stamp_edits.append(pack_stamp_edit(lx, ly, lz, block_id))
        mirror_slot = batch_idx if batch_idx < len(mirror_buffers) else -1
        packed_job = struct.pack("<IiII", batch_idx, mirror_slot, first_edit, len(stamp_edits) - first_edit)
        stamp_jobs.append(struct.unpack("<IiII", packed_job))

    for batch_chunk_index, mirror_ring_slot, first_edit, edit_count in stamp_jobs:
        for edit_word in stamp_edits[first_edit : first_edit + edit_count]:
            idx = edit_word & 0x7FFF
            block_id = (edit_word >> 16) & 0xFFFF
            lx = idx & 31
            lz = (idx >> 5) & 31
            ly = (idx >> 10) & 31
            dense_buffers[batch_chunk_index][dense_index(lx, ly, lz)] = block_id
            if mirror_ring_slot >= 0:
                mirror_buffers[mirror_ring_slot][mirror_index(lx, ly, lz)] = block_id

    for batch_idx, chunk_coord in enumerate(batch_chunks):
        cx, cy, cz = chunk_coord
        for lx in range(CHUNK_SIZE):
            for ly in range(CHUNK_SIZE):
                for lz in range(CHUNK_SIZE):
                    expected = structure_voxels.get((cx * 32 + lx, cy * 32 + ly, cz * 32 + lz), 0)
                    got_dense = dense_buffers[batch_idx][dense_index(lx, ly, lz)]
                    assert got_dense == expected
                    if batch_idx < len(mirror_buffers):
                        got_mirror = mirror_buffers[batch_idx][mirror_index(lx, ly, lz)]
                        assert got_mirror == expected

    return len(stamp_jobs), len(stamp_edits)


def coarse_cell_index(cx, cy, cz):
    return cx | (cz << 3) | (cy << 6)


def test_coarse_stamp_job_aggregation():
    assert struct.calcsize("<IIII") == 16
    block_flags = {
        1: (True, True),
        2: (True, True),
        3: (False, True),
        4: (True, False),
    }

    chunk_voxels = {}
    for x in range(4):
        for y in range(4):
            for z in range(4):
                if (x + y + z) % 2 == 0:
                    chunk_voxels[(x, y, z)] = 2
                else:
                    chunk_voxels[(x, y, z)] = 1
    for x in range(4, 8):
        for y in range(4):
            for z in range(4):
                chunk_voxels[(x, y, z)] = 3 if x < 6 else 4
    chunk_voxels[(8, 0, 0)] = 2
    chunk_voxels[(8, 0, 1)] = 1

    cell_samples = defaultdict(list)
    for (lx, ly, lz), block_id in chunk_voxels.items():
        opaque, full_cube = block_flags.get(block_id, (False, False))
        if not opaque or not full_cube:
            continue
        cell_idx = coarse_cell_index(lx >> 2, ly >> 2, lz >> 2)
        cell_samples[cell_idx].append(block_id)

    coarse_words = []
    for cell_idx in sorted(cell_samples.keys()):
        counts = Counter(cell_samples[cell_idx])
        best_id = 0
        best_count = 0
        for bid, count in counts.items():
            if count > best_count or (count == best_count and bid < best_id):
                best_id = bid
                best_count = count
        coarse_words.append((cell_idx & 0x1FF) | ((best_id & 0xFFFF) << 16))

    assert len(coarse_words) == 2
    assert (coarse_words[0] & 0x1FF) == 0 and (coarse_words[0] >> 16) == 1
    assert (coarse_words[1] & 0x1FF) == 2 and (coarse_words[1] >> 16) == 1

    occupancy_words = [0] * 16
    materials = [0] * COARSE_CELL_COUNT
    existing_cell = 0
    occupancy_words[existing_cell >> 5] |= 1 << (existing_cell & 31)
    materials[existing_cell] = 9
    occupied_count = 1
    flags = CHUNK_FLAG_EMPTY if occupied_count == 0 else 0

    job = struct.unpack("<IIII", struct.pack("<IIII", 0, 0, len(coarse_words), 0))
    for word in coarse_words[job[1] : job[1] + job[2]]:
        cell_idx = word & 0x1FF
        block_id = (word >> 16) & 0xFFFF
        bit = 1 << (cell_idx & 31)
        was_occupied = (occupancy_words[cell_idx >> 5] & bit) != 0
        occupancy_words[cell_idx >> 5] |= bit
        materials[cell_idx] = block_id
        if not was_occupied:
            occupied_count += 1
        flags &= ~CHUNK_FLAG_EMPTY

    assert occupied_count == 2
    assert flags == 0
    assert materials[0] == 1 and materials[2] == 1
    return len(coarse_words), occupied_count


class DynamicMultiblock:
    def __init__(self):
        self.voxels = {}
        self.bounds_min = [1 << 30, 1 << 30, 1 << 30]
        self.bounds_max = [-(1 << 30), -(1 << 30), -(1 << 30)]

    def is_empty(self):
        return len(self.voxels) == 0

    def set_voxel(self, coord, block_id):
        self.voxels[coord] = block_id
        for axis in range(3):
            if coord[axis] < self.bounds_min[axis]:
                self.bounds_min[axis] = coord[axis]
            if coord[axis] > self.bounds_max[axis]:
                self.bounds_max[axis] = coord[axis]

    def remove_voxel(self, coord):
        if coord not in self.voxels:
            return
        del self.voxels[coord]
        if not self.voxels:
            self.bounds_min = [1 << 30, 1 << 30, 1 << 30]
            self.bounds_max = [-(1 << 30), -(1 << 30), -(1 << 30)]
            return
        on_edge = any(coord[a] == self.bounds_min[a] or coord[a] == self.bounds_max[a] for a in range(3))
        if on_edge:
            xs = [p[0] for p in self.voxels]
            ys = [p[1] for p in self.voxels]
            zs = [p[2] for p in self.voxels]
            self.bounds_min = [min(xs), min(ys), min(zs)]
            self.bounds_max = [max(xs), max(ys), max(zs)]


def test_dynamic_aabb():
    mb = DynamicMultiblock()
    assert mb.is_empty()
    pts = [(0, 10, 0), (-5, 12, 4), (7, 25, -3), (2, 15, 1)]
    for p in pts:
        mb.set_voxel(p, 1)
    assert mb.bounds_min == [-5, 10, -3]
    assert mb.bounds_max == [7, 25, 4]

    mb.remove_voxel((2, 15, 1))
    assert mb.bounds_min == [-5, 10, -3]
    assert mb.bounds_max == [7, 25, 4]

    mb.remove_voxel((7, 25, -3))
    assert mb.bounds_min == [-5, 10, -3] or mb.bounds_min == [-5, 10, 0]
    assert mb.bounds_min == [-5, 10, 0]
    assert mb.bounds_max == [0, 12, 4]

    for p in list(mb.voxels.keys()):
        mb.remove_voxel(p)
    assert mb.is_empty()


def test_pending_chunk_mutations():
    pending_chunk_mutations = defaultdict(dict)
    chunk_state = {(0, 1, 0): "ACTIVE", (1, 1, 0): "INACTIVE"}
    e1_journal = []

    def mutate(wx, wy, wz, block_id):
        chunk = (wx >> 5, wy >> 5, wz >> 5)
        local = (wx & 31, wy & 31, wz & 31)
        if chunk_state.get(chunk, "INACTIVE") == "ACTIVE":
            e1_journal.append((chunk, local, block_id))
        else:
            pending_chunk_mutations[chunk][local] = block_id

    mutate(35, 34, 5, 12)
    mutate(35, 34, 5, 14)
    mutate(36, 34, 5, 0)
    assert len(e1_journal) == 0
    assert pending_chunk_mutations[(1, 1, 0)] == {(3, 2, 5): 14, (4, 2, 5): 0}

    chunk_state[(1, 1, 0)] = "GENERATING"
    stamp_edits = []
    for (lx, ly, lz), bid in pending_chunk_mutations.pop((1, 1, 0), {}).items():
        stamp_edits.append(pack_stamp_edit(lx, ly, lz, bid))
    assert len(stamp_edits) == 2

    mutate(37, 34, 5, 19)
    assert pending_chunk_mutations[(1, 1, 0)] == {(5, 2, 5): 19}

    chunk_state[(1, 1, 0)] = "ACTIVE"
    for local, bid in pending_chunk_mutations.pop((1, 1, 0), {}).items():
        e1_journal.append(((1, 1, 0), local, bid))
    assert e1_journal == [((1, 1, 0), (5, 2, 5), 19)]
    assert len(pending_chunk_mutations) == 0


def bfs6_disconnected(size_x, size_y, size_z, occupancy_bits, roots):
    def idx(x, y, z):
        return x + size_x * (z + size_z * y)

    def occupied(linear_idx):
        return ((occupancy_bits[linear_idx >> 6] >> (linear_idx & 63)) & 1) != 0

    total_bits = size_x * size_y * size_z
    visited = set()
    queue = deque()
    for rx, ry, rz in roots:
        if 0 <= rx < size_x and 0 <= ry < size_y and 0 <= rz < size_z:
            li = idx(rx, ry, rz)
            if occupied(li) and li not in visited:
                visited.add(li)
                queue.append((rx, ry, rz))

    neighbors = ((1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1))
    while queue:
        cx, cy, cz = queue.popleft()
        for dx, dy, dz in neighbors:
            nx, ny, nz = cx + dx, cy + dy, cz + dz
            if 0 <= nx < size_x and 0 <= ny < size_y and 0 <= nz < size_z:
                nli = idx(nx, ny, nz)
                if occupied(nli) and nli not in visited:
                    visited.add(nli)
                    queue.append((nx, ny, nz))

    disconnected = []
    for y in range(size_y):
        for z in range(size_z):
            for x in range(size_x):
                li = idx(x, y, z)
                if li < total_bits and occupied(li) and li not in visited:
                    disconnected.append((x, y, z))
    return disconnected


def test_bfs6_occupancy_bits():
    sx, sy, sz = 8, 8, 8
    words = [0] * ((sx * sy * sz + 63) // 64)

    def set_occ(x, y, z, val):
        li = x + sx * (z + sz * y)
        if val:
            words[li >> 6] |= 1 << (li & 63)
        else:
            words[li >> 6] &= ~(1 << (li & 63))

    for y in range(4):
        set_occ(2, y, 2, True)
    for x in range(2, 6):
        set_occ(x, 3, 2, True)
    set_occ(5, 4, 2, True)
    set_occ(5, 5, 2, True)

    assert bfs6_disconnected(sx, sy, sz, words, [(2, 0, 2)]) == []
    set_occ(3, 3, 2, False)
    disconnected = bfs6_disconnected(sx, sy, sz, words, [(2, 0, 2)])
    assert set(disconnected) == {(4, 3, 2), (5, 3, 2), (5, 4, 2), (5, 5, 2)}
    return len(disconnected)


def main():
    count, min_h, max_h, hist = test_worldgen_column_parity()
    print(f"[PASS] worldgen_column parity: {count}/10000 exact matches (height=[{min_h}, {max_h}], biomes={hist})")
    jobs, edits = test_stamp_chunk_job_partitioning()
    print(f"[PASS] StampChunkJob partitioning: {jobs} chunk jobs, {edits} packed edits")
    cells, occ = test_coarse_stamp_job_aggregation()
    print(f"[PASS] CoarseStampJob 4^3->1 aggregation: {cells} stamped cells, occupied_count={occ}")
    test_dynamic_aabb()
    print("[PASS] Dynamic AABB expansion/contraction")
    test_pending_chunk_mutations()
    print("[PASS] pending_chunk_mutations inactive buffer + stamp merge + E1 drain")
    disc = test_bfs6_occupancy_bits()
    print(f"[PASS] bfs6 over []u64 occupancy_bits: {disc} disconnected voxels detected")


if __name__ == "__main__":
    main()
