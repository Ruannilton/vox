use vox_vpack::audio::{AudioCategory, AudioEventKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AudioNumberScope {
    Event,
    EventLayer,
    Material,
    Zone,
    ZoneTime,
    ZoneLayer,
    ZoneLayerInterval,
    ZoneLayerTime,
    Modal,
    ModalMode,
    Noise,
    Granular,
    TriggerBox,
    Marker,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct AudioNumberSpec {
    pub(crate) scope: AudioNumberScope,
    pub(crate) pointer: &'static str,
    pub(crate) label: &'static str,
    pub(crate) min: f32,
    pub(crate) max: f32,
    pub(crate) step: f32,
    pub(crate) is_integer: bool,
    pub(crate) default: f32,
}

pub(crate) const BLOCK_AUDIO_EVENTS: [AudioEventKind; 8] = [
    AudioEventKind::BlockStep,
    AudioEventKind::BlockBreak,
    AudioEventKind::BlockPlace,
    AudioEventKind::BlockHit,
    AudioEventKind::BlockInteract,
    AudioEventKind::BlockCollapse,
    AudioEventKind::WindFoliageRustle,
    AudioEventKind::WindApertureWhistle,
];

pub(crate) const MOB_AUDIO_EVENTS: [AudioEventKind; 13] = [
    AudioEventKind::MobAmbient,
    AudioEventKind::MobIdle,
    AudioEventKind::MobWalk,
    AudioEventKind::MobGraze,
    AudioEventKind::MobFlee,
    AudioEventKind::MobChase,
    AudioEventKind::MobAttack,
    AudioEventKind::MobDrink,
    AudioEventKind::MobSleep,
    AudioEventKind::MobHurt,
    AudioEventKind::MobDeath,
    AudioEventKind::MobAnimationStart,
    AudioEventKind::MobAnimationMarker,
];

pub(crate) const AUDIO_NUMBERS: &[AudioNumberSpec] = &[
    decimal(AudioNumberScope::Event, "/gain", "Volume", 0.0, 4.0, 1.0),
    decimal(
        AudioNumberScope::Event,
        "/gain_jitter",
        "Variação do volume",
        0.0,
        1.0,
        0.0,
    ),
    decimal(AudioNumberScope::Event, "/pitch", "Tom", 0.25, 4.0, 1.0),
    decimal(
        AudioNumberScope::Event,
        "/pitch_jitter",
        "Variação do tom",
        0.0,
        1.0,
        0.0,
    ),
    whole(
        AudioNumberScope::Event,
        "/radius",
        "Alcance (blocos)",
        1.0,
        160.0,
        24.0,
    ),
    whole(
        AudioNumberScope::Event,
        "/cooldown_ms",
        "Intervalo mínimo (ms)",
        0.0,
        10_000.0,
        0.0,
    ),
    whole(
        AudioNumberScope::Event,
        "/priority",
        "Prioridade",
        0.0,
        255.0,
        50.0,
    ),
    decimal(
        AudioNumberScope::EventLayer,
        "/gain",
        "Volume da camada",
        0.0,
        4.0,
        1.0,
    ),
    decimal(
        AudioNumberScope::EventLayer,
        "/pitch",
        "Tom da camada",
        0.25,
        4.0,
        1.0,
    ),
    decimal(
        AudioNumberScope::Material,
        "/absorption",
        "Absorção",
        0.0,
        1.0,
        0.2,
    ),
    decimal(
        AudioNumberScope::Material,
        "/reflectivity",
        "Reflexão",
        0.0,
        1.0,
        0.8,
    ),
    decimal(
        AudioNumberScope::Material,
        "/transmission",
        "Passagem pela parede",
        0.0,
        1.0,
        0.15,
    ),
    whole(
        AudioNumberScope::Material,
        "/lowpass_hz",
        "Corte de agudos (Hz)",
        20.0,
        20_000.0,
        900.0,
    ),
    whole(
        AudioNumberScope::Zone,
        "/priority",
        "Prioridade",
        -100.0,
        100.0,
        0.0,
    ),
    decimal(
        AudioNumberScope::Zone,
        "/fade_seconds",
        "Transição (s)",
        0.0,
        60.0,
        3.0,
    ),
    decimal(
        AudioNumberScope::Zone,
        "/fade_blocks",
        "Transição (blocos)",
        0.0,
        32.0,
        2.0,
    ),
    decimal(
        AudioNumberScope::ZoneTime,
        "/from",
        "Do horário (0 a 1)",
        0.0,
        1.0,
        0.25,
    ),
    decimal(
        AudioNumberScope::ZoneTime,
        "/to",
        "Até o horário (0 a 1)",
        0.0,
        1.0,
        0.75,
    ),
    decimal(
        AudioNumberScope::ZoneLayer,
        "/gain",
        "Volume da camada",
        0.0,
        4.0,
        1.0,
    ),
    decimal(
        AudioNumberScope::ZoneLayer,
        "/pitch",
        "Tom da camada",
        0.25,
        4.0,
        1.0,
    ),
    decimal(
        AudioNumberScope::ZoneLayer,
        "/pitch_jitter",
        "Variação do tom",
        0.0,
        1.0,
        0.0,
    ),
    decimal(
        AudioNumberScope::ZoneLayer,
        "/wind",
        "Seguir o vento",
        0.0,
        1.0,
        0.0,
    ),
    decimal(
        AudioNumberScope::ZoneLayerInterval,
        "/0",
        "Espera mínima (s)",
        0.5,
        600.0,
        6.0,
    ),
    decimal(
        AudioNumberScope::ZoneLayerInterval,
        "/1",
        "Espera máxima (s)",
        0.5,
        600.0,
        20.0,
    ),
    decimal(
        AudioNumberScope::ZoneLayerTime,
        "/from",
        "Do horário (0 a 1)",
        0.0,
        1.0,
        0.25,
    ),
    decimal(
        AudioNumberScope::ZoneLayerTime,
        "/to",
        "Até o horário (0 a 1)",
        0.0,
        1.0,
        0.75,
    ),
    decimal(
        AudioNumberScope::Modal,
        "/transient_gain",
        "Volume do estalo",
        0.0,
        4.0,
        0.0,
    ),
    precise(
        AudioNumberScope::Modal,
        "/transient_seconds",
        "Duração do estalo (s)",
        0.001,
        2.0,
        0.02,
    ),
    whole(
        AudioNumberScope::Modal,
        "/transient_lowpass_hz",
        "Corte do estalo (Hz)",
        20.0,
        20_000.0,
        6_000.0,
    ),
    whole(
        AudioNumberScope::ModalMode,
        "/frequency",
        "Frequência (Hz)",
        20.0,
        20_000.0,
        220.0,
    ),
    precise(
        AudioNumberScope::ModalMode,
        "/decay_seconds",
        "Duração (s)",
        0.001,
        10.0,
        0.1,
    ),
    decimal(
        AudioNumberScope::ModalMode,
        "/gain",
        "Volume",
        0.0,
        4.0,
        0.5,
    ),
    whole(
        AudioNumberScope::Noise,
        "/lowpass_hz",
        "Corte de agudos (Hz)",
        20.0,
        20_000.0,
        1_200.0,
    ),
    whole(
        AudioNumberScope::Noise,
        "/highpass_hz",
        "Corte de graves (Hz)",
        20.0,
        20_000.0,
        20.0,
    ),
    decimal(
        AudioNumberScope::Noise,
        "/modulation_hz",
        "Ondulações por segundo",
        0.0,
        40.0,
        0.0,
    ),
    decimal(
        AudioNumberScope::Noise,
        "/modulation_depth",
        "Força da ondulação",
        0.0,
        1.0,
        0.0,
    ),
    decimal(
        AudioNumberScope::Noise,
        "/attack_seconds",
        "Entrada (s)",
        0.0,
        10.0,
        0.0,
    ),
    decimal(
        AudioNumberScope::Noise,
        "/duration_seconds",
        "Duração (s, 0 = sem fim)",
        0.0,
        600.0,
        0.0,
    ),
    decimal(
        AudioNumberScope::Granular,
        "/grains_per_second",
        "Grãos por segundo",
        0.1,
        400.0,
        60.0,
    ),
    precise(
        AudioNumberScope::Granular,
        "/grain_seconds/0",
        "Grão mínimo (s)",
        0.001,
        1.0,
        0.01,
    ),
    precise(
        AudioNumberScope::Granular,
        "/grain_seconds/1",
        "Grão máximo (s)",
        0.001,
        1.0,
        0.04,
    ),
    whole(
        AudioNumberScope::Granular,
        "/frequency_hz/0",
        "Frequência mínima (Hz)",
        20.0,
        20_000.0,
        400.0,
    ),
    whole(
        AudioNumberScope::Granular,
        "/frequency_hz/1",
        "Frequência máxima (Hz)",
        20.0,
        20_000.0,
        1_800.0,
    ),
    decimal(
        AudioNumberScope::Granular,
        "/noise",
        "Parte de ruído",
        0.0,
        1.0,
        0.0,
    ),
    decimal(
        AudioNumberScope::Granular,
        "/glide",
        "Deslize do tom",
        -2.0,
        2.0,
        0.0,
    ),
    decimal(
        AudioNumberScope::Granular,
        "/duration_seconds",
        "Duração (s, 0 = sem fim)",
        0.0,
        600.0,
        0.0,
    ),
    whole(
        AudioNumberScope::TriggerBox,
        "/min/0",
        "Início X",
        -4096.0,
        4096.0,
        0.0,
    ),
    whole(
        AudioNumberScope::TriggerBox,
        "/min/1",
        "Início Y",
        -4096.0,
        4096.0,
        0.0,
    ),
    whole(
        AudioNumberScope::TriggerBox,
        "/min/2",
        "Início Z",
        -4096.0,
        4096.0,
        0.0,
    ),
    whole(
        AudioNumberScope::TriggerBox,
        "/max/0",
        "Fim X",
        -4096.0,
        4096.0,
        0.0,
    ),
    whole(
        AudioNumberScope::TriggerBox,
        "/max/1",
        "Fim Y",
        -4096.0,
        4096.0,
        0.0,
    ),
    whole(
        AudioNumberScope::TriggerBox,
        "/max/2",
        "Fim Z",
        -4096.0,
        4096.0,
        0.0,
    ),
    whole(
        AudioNumberScope::TriggerBox,
        "/priority",
        "Prioridade",
        -100.0,
        100.0,
        0.0,
    ),
    decimal(
        AudioNumberScope::TriggerBox,
        "/fade_blocks",
        "Transição (blocos)",
        0.0,
        32.0,
        2.0,
    ),
    decimal(
        AudioNumberScope::Marker,
        "/time",
        "Tempo (s)",
        0.0,
        600.0,
        0.0,
    ),
    decimal(
        AudioNumberScope::Marker,
        "/intensity",
        "Intensidade",
        0.0,
        1.0,
        1.0,
    ),
];

pub(crate) fn audio_numbers_of(
    scope: AudioNumberScope,
) -> impl Iterator<Item = (usize, &'static AudioNumberSpec)> {
    AUDIO_NUMBERS
        .iter()
        .enumerate()
        .filter(move |(_, spec)| spec.scope == scope)
}

pub(crate) fn audio_event_label(kind: AudioEventKind) -> &'static str {
    match kind {
        AudioEventKind::BlockStep => "Passo no bloco",
        AudioEventKind::BlockBreak => "Quebrar bloco",
        AudioEventKind::BlockPlace => "Colocar bloco",
        AudioEventKind::BlockHit => "Golpe no bloco",
        AudioEventKind::BlockCollapse => "Desabamento",
        AudioEventKind::BlockInteract => "Usar bloco",
        AudioEventKind::MobIdle => "Parado",
        AudioEventKind::MobWalk => "Andar",
        AudioEventKind::MobGraze => "Pastar",
        AudioEventKind::MobFlee => "Fugir",
        AudioEventKind::MobChase => "Perseguir",
        AudioEventKind::MobAttack => "Atacar",
        AudioEventKind::MobDrink => "Beber",
        AudioEventKind::MobSleep => "Dormir",
        AudioEventKind::MobHurt => "Ser ferido",
        AudioEventKind::MobDeath => "Morrer",
        AudioEventKind::MobAmbient => "Voz ocasional",
        AudioEventKind::MobAnimationStart => "Início de animação",
        AudioEventKind::MobAnimationMarker => "Marcador de animação",
        AudioEventKind::FluidEnter => "Entrar na água",
        AudioEventKind::FluidExit => "Sair da água",
        AudioEventKind::FluidSubmerge => "Mergulhar",
        AudioEventKind::FluidEmerge => "Voltar à superfície",
        AudioEventKind::FluidFlow => "Correnteza",
        AudioEventKind::WindGust => "Rajada de vento",
        AudioEventKind::WindFoliageRustle => "Vento na folhagem",
        AudioEventKind::WindApertureWhistle => "Assobio em frestas",
        AudioEventKind::ZoneEnter => "Entrar em uma zona",
        AudioEventKind::ZoneExit => "Sair de uma zona",
        AudioEventKind::UiAction => "Ação na interface",
    }
}

pub(crate) fn audio_category_label(category: AudioCategory) -> &'static str {
    match category {
        AudioCategory::Ambience => "Ambiente",
        AudioCategory::Effects => "Efeitos",
        AudioCategory::Mobs => "Mobs",
        AudioCategory::Music => "Música",
        AudioCategory::Ui => "Interface",
    }
}

const fn decimal(
    scope: AudioNumberScope,
    pointer: &'static str,
    label: &'static str,
    min: f32,
    max: f32,
    default: f32,
) -> AudioNumberSpec {
    number(scope, pointer, label, [min, max, 0.05], false, default)
}

const fn precise(
    scope: AudioNumberScope,
    pointer: &'static str,
    label: &'static str,
    min: f32,
    max: f32,
    default: f32,
) -> AudioNumberSpec {
    number(scope, pointer, label, [min, max, 0.001], false, default)
}

const fn whole(
    scope: AudioNumberScope,
    pointer: &'static str,
    label: &'static str,
    min: f32,
    max: f32,
    default: f32,
) -> AudioNumberSpec {
    number(scope, pointer, label, [min, max, 1.0], true, default)
}

const fn number(
    scope: AudioNumberScope,
    pointer: &'static str,
    label: &'static str,
    [min, max, step]: [f32; 3],
    is_integer: bool,
    default: f32,
) -> AudioNumberSpec {
    AudioNumberSpec {
        scope,
        pointer,
        label,
        min,
        max,
        step,
        is_integer,
        default,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_defaults_stay_inside_their_limits() {
        for spec in AUDIO_NUMBERS {
            assert!(
                (spec.min..=spec.max).contains(&spec.default),
                "{:?} {}",
                spec.scope,
                spec.pointer
            );
            assert!(spec.pointer.starts_with('/'));
        }
    }

    #[test]
    fn contextual_events_cover_every_block_and_mob_event() {
        use vox_vpack::audio::AudioTargetDomain;
        for kind in AudioEventKind::ALL {
            assert!(!audio_event_label(kind).is_empty());
            match kind.target_domain() {
                AudioTargetDomain::Block => assert!(BLOCK_AUDIO_EVENTS.contains(&kind)),
                AudioTargetDomain::Mob => assert!(MOB_AUDIO_EVENTS.contains(&kind)),
                AudioTargetDomain::Fluid | AudioTargetDomain::None => {}
            }
        }
    }
}
