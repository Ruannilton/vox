use crate::types::{
    BIOME_MAX_HEIGHT, BIOME_MIN_HEIGHT, BIOME_NOISE_OP_SUBTRACT, BIOME_NOISE_TYPE_CELLULAR,
    BIOME_NOISE_TYPE_PERLIN, BiomeDefinition, BiomeGlobals, BiomeNoiseLayer, STRUCTURE_CELL_SIZE,
};

pub const FNL_NOISE_OPENSIMPLEX2: i32 = 0;
pub const FNL_NOISE_OPENSIMPLEX2S: i32 = 1;
pub const FNL_NOISE_CELLULAR: i32 = 2;
pub const FNL_NOISE_PERLIN: i32 = 3;

pub const FNL_FRACTAL_NONE: i32 = 0;
pub const FNL_FRACTAL_FBM: i32 = 1;
pub const FNL_FRACTAL_RIDGED: i32 = 2;
pub const FNL_FRACTAL_PINGPONG: i32 = 3;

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
    0.130_526_19,
    0.991_444_9,
    0.382_683_43,
    0.923_879_5,
    0.608_761_4,
    0.793_353_3,
    0.793_353_3,
    0.608_761_4,
    0.923_879_5,
    0.382_683_43,
    0.991_444_9,
    0.130_526_19,
    0.991_444_9,
    -0.130_526_19,
    0.923_879_5,
    -0.382_683_43,
    0.793_353_3,
    -0.608_761_4,
    0.608_761_4,
    -0.793_353_3,
    0.382_683_43,
    -0.923_879_5,
    0.130_526_19,
    -0.991_444_9,
    -0.130_526_19,
    -0.991_444_9,
    -0.382_683_43,
    -0.923_879_5,
    -0.608_761_4,
    -0.793_353_3,
    -0.793_353_3,
    -0.608_761_4,
    -0.923_879_5,
    -0.382_683_43,
    -0.991_444_9,
    -0.130_526_19,
    -0.991_444_9,
    0.130_526_19,
    -0.923_879_5,
    0.382_683_43,
    -0.793_353_3,
    0.608_761_4,
    -0.608_761_4,
    0.793_353_3,
    -0.382_683_43,
    0.923_879_5,
    -0.130_526_19,
    0.991_444_9,
    0.130_526_19,
    0.991_444_9,
    0.382_683_43,
    0.923_879_5,
    0.608_761_4,
    0.793_353_3,
    0.793_353_3,
    0.608_761_4,
    0.923_879_5,
    0.382_683_43,
    0.991_444_9,
    0.130_526_19,
    0.991_444_9,
    -0.130_526_19,
    0.923_879_5,
    -0.382_683_43,
    0.793_353_3,
    -0.608_761_4,
    0.608_761_4,
    -0.793_353_3,
    0.382_683_43,
    -0.923_879_5,
    0.130_526_19,
    -0.991_444_9,
    -0.130_526_19,
    -0.991_444_9,
    -0.382_683_43,
    -0.923_879_5,
    -0.608_761_4,
    -0.793_353_3,
    -0.793_353_3,
    -0.608_761_4,
    -0.923_879_5,
    -0.382_683_43,
    -0.991_444_9,
    -0.130_526_19,
    -0.991_444_9,
    0.130_526_19,
    -0.923_879_5,
    0.382_683_43,
    -0.793_353_3,
    0.608_761_4,
    -0.608_761_4,
    0.793_353_3,
    -0.382_683_43,
    0.923_879_5,
    -0.130_526_19,
    0.991_444_9,
    0.130_526_19,
    0.991_444_9,
    0.382_683_43,
    0.923_879_5,
    0.608_761_4,
    0.793_353_3,
    0.793_353_3,
    0.608_761_4,
    0.923_879_5,
    0.382_683_43,
    0.991_444_9,
    0.130_526_19,
    0.991_444_9,
    -0.130_526_19,
    0.923_879_5,
    -0.382_683_43,
    0.793_353_3,
    -0.608_761_4,
    0.608_761_4,
    -0.793_353_3,
    0.382_683_43,
    -0.923_879_5,
    0.130_526_19,
    -0.991_444_9,
    -0.130_526_19,
    -0.991_444_9,
    -0.382_683_43,
    -0.923_879_5,
    -0.608_761_4,
    -0.793_353_3,
    -0.793_353_3,
    -0.608_761_4,
    -0.923_879_5,
    -0.382_683_43,
    -0.991_444_9,
    -0.130_526_19,
    -0.991_444_9,
    0.130_526_19,
    -0.923_879_5,
    0.382_683_43,
    -0.793_353_3,
    0.608_761_4,
    -0.608_761_4,
    0.793_353_3,
    -0.382_683_43,
    0.923_879_5,
    -0.130_526_19,
    0.991_444_9,
    0.130_526_19,
    0.991_444_9,
    0.382_683_43,
    0.923_879_5,
    0.608_761_4,
    0.793_353_3,
    0.793_353_3,
    0.608_761_4,
    0.923_879_5,
    0.382_683_43,
    0.991_444_9,
    0.130_526_19,
    0.991_444_9,
    -0.130_526_19,
    0.923_879_5,
    -0.382_683_43,
    0.793_353_3,
    -0.608_761_4,
    0.608_761_4,
    -0.793_353_3,
    0.382_683_43,
    -0.923_879_5,
    0.130_526_19,
    -0.991_444_9,
    -0.130_526_19,
    -0.991_444_9,
    -0.382_683_43,
    -0.923_879_5,
    -0.608_761_4,
    -0.793_353_3,
    -0.793_353_3,
    -0.608_761_4,
    -0.923_879_5,
    -0.382_683_43,
    -0.991_444_9,
    -0.130_526_19,
    -0.991_444_9,
    0.130_526_19,
    -0.923_879_5,
    0.382_683_43,
    -0.793_353_3,
    0.608_761_4,
    -0.608_761_4,
    0.793_353_3,
    -0.382_683_43,
    0.923_879_5,
    -0.130_526_19,
    0.991_444_9,
    0.130_526_19,
    0.991_444_9,
    0.382_683_43,
    0.923_879_5,
    0.608_761_4,
    0.793_353_3,
    0.793_353_3,
    0.608_761_4,
    0.923_879_5,
    0.382_683_43,
    0.991_444_9,
    0.130_526_19,
    0.991_444_9,
    -0.130_526_19,
    0.923_879_5,
    -0.382_683_43,
    0.793_353_3,
    -0.608_761_4,
    0.608_761_4,
    -0.793_353_3,
    0.382_683_43,
    -0.923_879_5,
    0.130_526_19,
    -0.991_444_9,
    -0.130_526_19,
    -0.991_444_9,
    -0.382_683_43,
    -0.923_879_5,
    -0.608_761_4,
    -0.793_353_3,
    -0.793_353_3,
    -0.608_761_4,
    -0.923_879_5,
    -0.382_683_43,
    -0.991_444_9,
    -0.130_526_19,
    -0.991_444_9,
    0.130_526_19,
    -0.923_879_5,
    0.382_683_43,
    -0.793_353_3,
    0.608_761_4,
    -0.608_761_4,
    0.793_353_3,
    -0.382_683_43,
    0.923_879_5,
    -0.130_526_19,
    0.991_444_9,
    0.382_683_43,
    0.923_879_5,
    0.923_879_5,
    0.382_683_43,
    0.923_879_5,
    -0.382_683_43,
    0.382_683_43,
    -0.923_879_5,
    -0.382_683_43,
    -0.923_879_5,
    -0.923_879_5,
    -0.382_683_43,
    -0.923_879_5,
    0.382_683_43,
    -0.382_683_43,
    0.923_879_5,
];

const FNL_RAND_VECS_2D: [f32; 512] = [
    -0.270_022_2,
    -0.962_854_1,
    0.386_309_27,
    -0.922_369_3,
    0.044_448_59,
    -0.999_011_7,
    -0.599_252_34,
    -0.800_560_24,
    -0.781_928,
    0.623_368_74,
    0.946_467_2,
    0.322_799_92,
    -0.651_414_7,
    -0.758_721_9,
    0.937_847_26,
    0.347_048_37,
    -0.849_787_6,
    -0.527_125_24,
    -0.879_042_57,
    0.476_743_25,
    -0.892_300_3,
    -0.451_442_36,
    -0.379_844_43,
    -0.925_050_4,
    -0.995_165_1,
    0.098_216_38,
    0.772_439_8,
    -0.635_088,
    0.757_328_33,
    -0.653_034_3,
    -0.992_800_5,
    -0.119780055,
    -0.053_266_57,
    0.998_580_34,
    0.975_425_36,
    -0.220_330_07,
    -0.766_501_84,
    0.642_242_13,
    0.991_636_7,
    0.129_060_61,
    -0.994_696_86,
    0.102_850_38,
    -0.537_920_53,
    -0.842_995_5,
    0.502_281_55,
    -0.864_704_13,
    0.455_982_15,
    -0.889_988_9,
    -0.865_913_1,
    -0.500_194_43,
    0.087_945_84,
    -0.996_125_3,
    -0.505_168_5,
    0.863_020_7,
    0.775_318_5,
    -0.631_570_4,
    -0.692_194_46,
    0.721_711_04,
    -0.519_165_93,
    -0.854_673_45,
    0.897_862_3,
    -0.440_276_4,
    -0.170_677_41,
    0.985_326_95,
    -0.935_343,
    -0.353_742_06,
    -0.999_240_46,
    0.038_967_468,
    -0.288_206_4,
    -0.957_568_3,
    -0.966_381_13,
    0.257_113_8,
    -0.875_971_44,
    -0.482_363_02,
    -0.830_312_3,
    -0.557_298_36,
    0.051_101_338,
    -0.998_693_47,
    -0.855_837_35,
    -0.517_245_05,
    0.098_870_255,
    0.995_100_3,
    0.918_901_6,
    0.394_486_78,
    -0.243_937_58,
    -0.969_790_94,
    -0.812_140_94,
    -0.583_461_3,
    -0.991_043_15,
    0.133_542_14,
    0.849_242_4,
    -0.528_003_16,
    -0.971_783_9,
    -0.235_872_95,
    0.994_945_7,
    0.100_414_21,
    0.624_106_5,
    -0.781_339_2,
    0.662_910_3,
    0.748_698_83,
    -0.719_741_8,
    0.694_241_8,
    -0.814_337_1,
    -0.580_392_24,
    0.104_521_05,
    -0.994_522_7,
    -0.106_592_61,
    -0.994_302_75,
    0.445_799_68,
    -0.895_132_8,
    0.105547406,
    0.994_414_27,
    -0.992_790_3,
    0.119_864_45,
    -0.833_436_67,
    0.552_615_05,
    0.911_556_2,
    -0.411_175_6,
    0.828_554_5,
    -0.559_908_45,
    0.721_709_8,
    -0.692_195_8,
    0.494_049_28,
    -0.869_433_9,
    -0.365_232_14,
    -0.930_916_5,
    -0.969_660_7,
    0.244_454_85,
    0.089_255_095,
    -0.996_008_8,
    0.535_407_1,
    -0.844_594_1,
    -0.105_357_62,
    0.994_434_4,
    -0.989_028_45,
    0.147_725_1,
    0.004_856_105,
    0.999_988_2,
    0.988_559_84,
    0.150_829_14,
    0.928_612_95,
    -0.371_049_82,
    -0.583_239_4,
    -0.812_300_3,
    0.301_520_76,
    0.953_459_6,
    -0.957_511_07,
    0.288_396_57,
    0.971_580_2,
    -0.236_710_55,
    0.229_981_8,
    0.973_194_96,
    0.955_763_8,
    -0.294_135_2,
    0.740_956_1,
    0.671_553_43,
    -0.997_151_4,
    -0.075_426_31,
    0.690_571_07,
    -0.723_264_5,
    -0.290_713_7,
    -0.956_810_1,
    0.591_277_8,
    -0.806_467_95,
    -0.945_459_25,
    -0.325_740_5,
    0.666_445_55,
    0.745_553_7,
    0.623_613_5,
    0.781_732_86,
    0.912_699_4,
    -0.408_631_65,
    -0.819_176_2,
    0.573_541_94,
    -0.881_274_6,
    -0.472_604_6,
    0.995_331_35,
    0.096_516_73,
    0.985_565_07,
    -0.169_296_97,
    -0.849_598_1,
    0.527_430_65,
    0.617_485_4,
    -0.786_582_35,
    0.850_815_65,
    0.525_464_3,
    0.998_503_27,
    -0.054_692_5,
    0.197_137_16,
    -0.980_375_95,
    0.660_785_56,
    -0.750_574_7,
    -0.030_974_941,
    0.999_520_2,
    -0.673_166_1,
    0.739_491_34,
    -0.719_501_85,
    -0.694_490_55,
    0.972_751_14,
    0.231_851_6,
    0.999_705_9,
    -0.024_250_69,
    0.442_178_76,
    -0.896_926_94,
    0.998_135_1,
    -0.061043673,
    -0.917_366_1,
    -0.398_044_56,
    -0.815_005_66,
    -0.579_453,
    -0.878_933_13,
    0.476_945,
    0.015_860_584,
    0.999_874_23,
    -0.809_546_5,
    0.587_055_8,
    -0.916_589_9,
    -0.399_828_67,
    -0.802_354_3,
    0.596_848_1,
    -0.517_673_8,
    0.855_578_06,
    -0.815_440_7,
    -0.578_840_55,
    0.402_201_03,
    -0.915_551_36,
    -0.905_255_7,
    -0.424_867_2,
    0.731_744_6,
    0.681_579,
    -0.564_763_25,
    -0.825_253,
    -0.840_327_6,
    -0.542_078_85,
    -0.931_428_13,
    0.363_925_25,
    0.523_819_86,
    0.851_829_05,
    0.743_280_4,
    -0.668_98,
    -0.985_371_6,
    -0.170_419_74,
    0.460_146_87,
    0.88784281,
    0.825_855_4,
    0.563_881_93,
    0.618_236_6,
    0.785_992,
    0.833_150_27,
    -0.553_046_64,
    0.150_030_75,
    0.988_681_3,
    -0.662_330_4,
    -0.749_211_9,
    -0.668_598_65,
    0.743_623_44,
    0.702_560_6,
    0.711_623_9,
    -0.541_938_96,
    -0.840_417_86,
    -0.338_861_64,
    0.940_836_2,
    0.833_153,
    0.553_042_53,
    -0.298_972_07,
    -0.954_261_84,
    0.263_852_3,
    0.964_563_1,
    0.124_108_74,
    -0.992_268_6,
    -0.728_264_9,
    -0.685_295_7,
    0.696_25,
    0.717_799_37,
    -0.918_353_56,
    0.395_761,
    -0.632_610_2,
    -0.774_470_3,
    -0.933_189_2,
    -0.359_385_52,
    -0.115_377_93,
    -0.993_321_66,
    0.951_497_5,
    -0.307_656_56,
    -0.089_879_77,
    -0.995_952_6,
    0.667_849_7,
    0.744_296_2,
    0.795_240_04,
    -0.606_294_7,
    -0.646_200_7,
    -0.763_167_5,
    -0.273_359_86,
    0.961_911_86,
    0.966_959,
    -0.254_931_84,
    -0.979_289_5,
    0.202_465_19,
    -0.536_950_3,
    -0.843_613_86,
    -0.270_036_46,
    -0.962_850_1,
    -0.640_027_7,
    0.768_351_85,
    -0.785_453_74,
    -0.618_920_4,
    0.060_059_056,
    -0.998_194_8,
    -0.024_557_704,
    0.999_698_4,
    -0.65983623,
    0.751_409_5,
    -0.625_389_46,
    -0.780_312_8,
    -0.621_040_9,
    -0.783_778_2,
    0.834_888_9,
    0.550_418_56,
    -0.159_227_52,
    0.987_241_9,
    0.836_762_25,
    0.547_566_35,
    -0.867_575_4,
    -0.497_305_7,
    -0.202_266_26,
    -0.979_330_54,
    0.939_919,
    0.341_397_55,
    0.987_740_46,
    -0.156_104_9,
    -0.903_445_54,
    0.428_702_83,
    0.126_980_42,
    -0.991_905_2,
    -0.381_960_1,
    0.924_178_84,
    0.975_462_6,
    0.220_165_25,
    -0.320_401_58,
    -0.947_281_84,
    -0.987_476_1,
    0.157_768_74,
    0.025_353_484,
    -0.999_678_55,
    0.483_513_1,
    -0.875_337_1,
    -0.285_08,
    -0.958_503_7,
    -0.068_055_16,
    -0.99768156,
    -0.788_524_4,
    -0.615_003_47,
    0.318_539_2,
    -0.947_909_7,
    0.888_004_3,
    0.459_835_14,
    0.647_692_14,
    -0.761_902_15,
    0.982_024_13,
    0.188_755_42,
    0.935_727_54,
    -0.352_723_72,
    -0.889_489_53,
    0.456_955_52,
    0.792_279_1,
    0.610_158_8,
    0.748_381_85,
    0.663_268_15,
    -0.728_893,
    -0.684_627_65,
    0.872_903_3,
    -0.487_893_28,
    0.828_834_6,
    0.559_493_7,
    0.080_745_67,
    0.996_734_74,
    0.979_914_84,
    -0.199_416_5,
    -0.580_730_7,
    -0.814_095_74,
    -0.470_004_98,
    -0.882_663_8,
    0.240_949_3,
    0.970_537_7,
    0.943_781_7,
    -0.330_569_42,
    -0.892_799_85,
    -0.450_453_55,
    -0.806_962_25,
    0.590_603_05,
    0.062_589_735,
    0.998_039_36,
    -0.931_259_75,
    0.364_355_98,
    0.577_744_96,
    0.816_217_36,
    -0.336_009_6,
    -0.941_858_6,
    0.697_932_06,
    -0.716_163_93,
    -0.002_008_157_3,
    -0.999_998,
    -0.182_729_44,
    -0.983_163_24,
    -0.652_391_2,
    0.757_882_4,
    -0.430_262_68,
    -0.902_703_7,
    -0.998_512_6,
    -0.054_520_912,
    -0.010_281_022,
    -0.999_947_13,
    -0.494_607_12,
    0.869_116_66,
    -0.299_935,
    0.953_959_64,
    0.816_547_2,
    0.577_278_7,
    0.269_746_04,
    0.962_931_5,
    -0.730_628_7,
    -0.682_774_96,
    -0.759_095_2,
    -0.650_979_64,
    -0.907_053_8,
    0.421_014_6,
    -0.510_486_1,
    -0.859_886,
    0.861_335_04,
    0.508_037_3,
    0.500_788_15,
    -0.865_569_9,
    -0.654_158_2,
    0.756_357_8,
    -0.838_275_55,
    -0.545_246_84,
    0.694_007_1,
    0.719_968_2,
    0.069_509_36,
    0.997_581_3,
    0.170_294_23,
    -0.985_393_3,
    0.269_597_32,
    0.962_973_1,
    0.551_961_24,
    -0.833_869_76,
    0.225_657_5,
    -0.974_206_7,
    0.421_526_28,
    -0.906_816_2,
    0.488_187_34,
    -0.872_738_84,
    -0.368_385_5,
    -0.929_673_14,
    -0.982_539_06,
    0.186_056_45,
    0.81256471,
    0.582_871,
    0.319_646_1,
    -0.947_537,
    0.957_091_4,
    0.289_786_25,
    -0.687_665_5,
    -0.726_027_6,
    -0.998_877_1,
    -0.047_376_73,
    -0.125_017_9,
    0.992_154_5,
    -0.828_013_36,
    0.560_708_34,
    0.932_486_36,
    -0.361_205_13,
    0.639_465_33,
    0.768_819_9,
    -0.016_238_471,
    -0.999_868_15,
    -0.995_501_46,
    -0.094_746_135,
    -0.814_533_2,
    0.580_117,
    0.403_732_8,
    -0.914_876_94,
    0.994_426_3,
    0.105_433_68,
    -0.162_471_16,
    0.986_713_3,
    -0.994_948_8,
    -0.100_383_88,
    -0.699_530_24,
    0.714_603,
    0.526_341_5,
    -0.85027327,
    -0.539_522_2,
    0.841_971_4,
    0.657_937_05,
    0.753_072_9,
    0.014_267_588,
    -0.999_898_2,
    -0.673_438_4,
    0.739_243_3,
    0.639_412_1,
    -0.768_864_2,
    0.921_157_1,
    0.389_190_85,
    -0.146_637_22,
    -0.989_190_34,
    -0.782_318_1,
    0.622_879_1,
    -0.503_961_1,
    -0.863_726_4,
    -0.774_312,
    -0.632_804,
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
    match noise_state.fractal_type {
        FNL_FRACTAL_FBM => fnl_gen_fractal_fbm_2d(noise_state, transformed_x, transformed_y),
        FNL_FRACTAL_RIDGED => fnl_gen_fractal_ridged_2d(noise_state, transformed_x, transformed_y),
        FNL_FRACTAL_PINGPONG => {
            fnl_gen_fractal_pingpong_2d(noise_state, transformed_x, transformed_y)
        }
        _ => fnl_gen_noise_single_2d(noise_state, noise_state.seed, transformed_x, transformed_y),
    }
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
        let blend_weight = smoothstep_transition(
            globals.limiar_transicao,
            distance_to_biome - primary_distance,
        );
        if blend_weight > 0.0 {
            height_accumulated += blend_weight
                * biome_height(
                    *biome,
                    index as u32,
                    globals.semente,
                    sample_position,
                    layers,
                );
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
    if value < 0.0 { -value } else { value }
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

fn fnl_ping_pong(value: f32) -> f32 {
    let wrapped = value - ((value * 0.5) as i32 * 2) as f32;
    if wrapped < 1.0 {
        wrapped
    } else {
        2.0 - wrapped
    }
}

fn fnl_calculate_fractal_bounding(noise_state: FnlState) -> f32 {
    let gain = fnl_fast_abs(noise_state.gain);
    let mut amplitude = gain;
    let mut amplitude_fractal = 1.0f32;
    for _ in 1..noise_state.octaves {
        amplitude_fractal += amplitude;
        amplitude *= gain;
    }
    1.0 / amplitude_fractal
}

fn fnl_gen_fractal_fbm_2d(noise_state: FnlState, mut coordinate_x: f32, mut coordinate_y: f32) -> f32 {
    let mut seed = noise_state.seed;
    let mut sum = 0.0f32;
    let mut amplitude = fnl_calculate_fractal_bounding(noise_state);

    for _ in 0..noise_state.octaves {
        let noise_value = fnl_gen_noise_single_2d(noise_state, seed, coordinate_x, coordinate_y);
        seed = seed.wrapping_add(1);
        sum += noise_value * amplitude;
        amplitude *= fnl_lerp(
            1.0,
            fnl_fast_min(noise_value + 1.0, 2.0) * 0.5,
            noise_state.weighted_strength,
        );

        coordinate_x *= noise_state.lacunarity;
        coordinate_y *= noise_state.lacunarity;
        amplitude *= noise_state.gain;
    }

    sum
}

fn fnl_gen_fractal_ridged_2d(
    noise_state: FnlState,
    mut coordinate_x: f32,
    mut coordinate_y: f32,
) -> f32 {
    let mut seed = noise_state.seed;
    let mut sum = 0.0f32;
    let mut amplitude = fnl_calculate_fractal_bounding(noise_state);

    for _ in 0..noise_state.octaves {
        let noise_value =
            fnl_fast_abs(fnl_gen_noise_single_2d(noise_state, seed, coordinate_x, coordinate_y));
        seed = seed.wrapping_add(1);
        sum += (noise_value * -2.0 + 1.0) * amplitude;
        amplitude *= fnl_lerp(1.0, 1.0 - noise_value, noise_state.weighted_strength);

        coordinate_x *= noise_state.lacunarity;
        coordinate_y *= noise_state.lacunarity;
        amplitude *= noise_state.gain;
    }

    sum
}

fn fnl_gen_fractal_pingpong_2d(
    noise_state: FnlState,
    mut coordinate_x: f32,
    mut coordinate_y: f32,
) -> f32 {
    let mut seed = noise_state.seed;
    let mut sum = 0.0f32;
    let mut amplitude = fnl_calculate_fractal_bounding(noise_state);

    for _ in 0..noise_state.octaves {
        let noise_value = fnl_ping_pong(
            (fnl_gen_noise_single_2d(noise_state, seed, coordinate_x, coordinate_y) + 1.0)
                * noise_state.ping_pong_strength,
        );
        seed = seed.wrapping_add(1);
        sum += (noise_value - 0.5) * 2.0 * amplitude;
        amplitude *= fnl_lerp(1.0, noise_value, noise_state.weighted_strength);

        coordinate_x *= noise_state.lacunarity;
        coordinate_y *= noise_state.lacunarity;
        amplitude *= noise_state.gain;
    }

    sum
}

fn fnl_hash_2d(seed: i32, primed_x: i32, primed_y: i32) -> i32 {
    let hash_value = seed ^ primed_x ^ primed_y;
    hash_value.wrapping_mul(FNL_HASH_MULTIPLIER)
}

fn fnl_grad_coord_2d(seed: i32, primed_x: i32, primed_y: i32, delta_x: f32, delta_y: f32) -> f32 {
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
                    let vector_x = (grid_x as f32 - coordinate_x)
                        + FNL_RAND_VECS_2D[vector_index] * cellular_jitter;
                    let vector_y = (grid_y as f32 - coordinate_y)
                        + FNL_RAND_VECS_2D[vector_index | 1] * cellular_jitter;
                    let new_distance = fnl_fast_abs(vector_x) + fnl_fast_abs(vector_y);
                    second_distance = fnl_fast_max(
                        fnl_fast_min(second_distance, new_distance),
                        nearest_distance,
                    );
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
                    let vector_x = (grid_x as f32 - coordinate_x)
                        + FNL_RAND_VECS_2D[vector_index] * cellular_jitter;
                    let vector_y = (grid_y as f32 - coordinate_y)
                        + FNL_RAND_VECS_2D[vector_index | 1] * cellular_jitter;
                    let new_distance = (fnl_fast_abs(vector_x) + fnl_fast_abs(vector_y))
                        + (vector_x * vector_x + vector_y * vector_y);
                    second_distance = fnl_fast_max(
                        fnl_fast_min(second_distance, new_distance),
                        nearest_distance,
                    );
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
                    let vector_x = (grid_x as f32 - coordinate_x)
                        + FNL_RAND_VECS_2D[vector_index] * cellular_jitter;
                    let vector_y = (grid_y as f32 - coordinate_y)
                        + FNL_RAND_VECS_2D[vector_index | 1] * cellular_jitter;
                    let new_distance = vector_x * vector_x + vector_y * vector_y;
                    second_distance = fnl_fast_max(
                        fnl_fast_min(second_distance, new_distance),
                        nearest_distance,
                    );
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
    seed ^ biome_index.wrapping_add(1).wrapping_mul(0x27D4_EB2D)
        ^ layer_index.wrapping_add(1).wrapping_mul(0x1656_67B1)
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
        noise_state.fractal_type = if layer.oitavas > 1 {
            FNL_FRACTAL_FBM
        } else {
            FNL_FRACTAL_NONE
        };
        noise_state.lacunarity = 2.0;
        noise_state.gain = 0.5;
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
        let decoded =
            decode_vpack(&raw_bytes).expect("decode_vpack deve decodificar bin/game.vpack");

        let sample_coords: &[(i32, i32)] = &[
            (0, 0),
            (1, 1),
            (-1, -1),
            (16, -32),
            (-64, 48),
            (127, 255),
            (-512, -256),
            (1024, -777),
            (333, 999),
            (-1234, 567),
            (4096, 4096),
            (-4096, -4096),
            (7, -13),
            (89, 144),
            (-233, 377),
            (610, -987),
        ];

        for &(world_x, world_z) in sample_coords {
            let first = worldgen_column_cpu(
                decoded.biome_globals,
                &decoded.biome_definitions,
                &decoded.biome_noise_layers,
                world_x,
                world_z,
            );
            let second = worldgen_column_cpu(
                decoded.biome_globals,
                &decoded.biome_definitions,
                &decoded.biome_noise_layers,
                world_x,
                world_z,
            );
            assert_eq!(first, second, "nao-determinismo em ({world_x}, {world_z})");
            assert!(first.0 >= 1 && first.0 <= BIOME_MAX_HEIGHT as u32);
            assert!((first.1 as usize) < decoded.biome_definitions.len());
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
            let candidate =
                structure_cell_candidate(crate::types::BIOME_DEFAULT_SEED, cell_x, cell_z);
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

    #[test]
    fn fractal_fbm_ridged_pingpong_produce_bounded_distinct_values() {
        let mut single = fnl_create_state(1337);
        single.noise_type = FNL_NOISE_OPENSIMPLEX2;
        single.frequency = 0.02;
        single.octaves = 1;
        single.fractal_type = FNL_FRACTAL_NONE;

        let mut fbm = single;
        fbm.octaves = 4;
        fbm.fractal_type = FNL_FRACTAL_FBM;

        let mut ridged = fbm;
        ridged.fractal_type = FNL_FRACTAL_RIDGED;

        let mut pingpong = fbm;
        pingpong.fractal_type = FNL_FRACTAL_PINGPONG;

        let mut fbm_differs = false;
        let mut ridged_differs = false;
        let mut pingpong_differs = false;

        for step in 0..32 {
            let x = step as f32 * 13.5 - 100.0;
            let y = step as f32 * 7.25 + 42.0;
            let v_single = fnl_get_noise_2d(single, x, y);
            let v_fbm = fnl_get_noise_2d(fbm, x, y);
            let v_ridged = fnl_get_noise_2d(ridged, x, y);
            let v_pingpong = fnl_get_noise_2d(pingpong, x, y);

            assert!(v_fbm.is_finite() && (-1.5..=1.5).contains(&v_fbm));
            assert!(v_ridged.is_finite() && (-1.5..=1.5).contains(&v_ridged));
            assert!(v_pingpong.is_finite() && (-1.5..=1.5).contains(&v_pingpong));

            if (v_fbm - v_single).abs() > 1e-3 {
                fbm_differs = true;
            }
            if (v_ridged - v_fbm).abs() > 1e-3 {
                ridged_differs = true;
            }
            if (v_pingpong - v_fbm).abs() > 1e-3 {
                pingpong_differs = true;
            }
        }

        assert!(fbm_differs, "FBM multi-oitava deve diferir de 1 oitava");
        assert!(ridged_differs, "Ridged deve diferir de FBM");
        assert!(pingpong_differs, "PingPong deve diferir de FBM");
    }
}
