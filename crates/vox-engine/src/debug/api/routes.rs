use std::str::FromStr;

use serde_json::{Value, json};

use super::http::Request;
use super::mailbox::ApiError;
use super::main_queries::MainQuery;
use super::world_queries::WorldQuery;
use crate::debug::state::Page;
use crate::voxel_engine::ChunkState;

const DEFAULT_LIMIT: usize = 100;
const MAX_LIMIT: usize = 1000;

const POSITION: &[Parameter] = &[
    required("x", "inteiro"),
    required("y", "inteiro"),
    required("z", "inteiro"),
];

const ROUTES: &[Route] = &[
    Route {
        path: "/",
        description: "Lista de rotas",
        parameters: &[],
        build: |_| Ok(ApiQuery::Index),
    },
    Route {
        path: "/api/status",
        description: "Versão, quadro, tick, tempos, entidades, snapshot e memória",
        parameters: &[],
        build: |_| Ok(ApiQuery::Main(MainQuery::Status)),
    },
    Route {
        path: "/api/audio",
        description: "Saída, vozes, sons próximos com oclusão, zonas ativas e reverberação",
        parameters: &[],
        build: |_| Ok(ApiQuery::Main(MainQuery::Audio)),
    },
    Route {
        path: "/api/config",
        description: "Opções por seção, preset e valores efetivos",
        parameters: &[],
        build: |_| Ok(ApiQuery::Main(MainQuery::Config)),
    },
    Route {
        path: "/api/player",
        description: "Posição, direção, chunk, velocidade, bloco selecionado e mirado",
        parameters: &[],
        build: |_| Ok(ApiQuery::Main(MainQuery::Player)),
    },
    Route {
        path: "/api/mobs",
        description: "Total, contagem por espécie e lista de mobs",
        parameters: &[
            optional("species", "nome ou id da espécie"),
            optional("limit", "0 a 1000, padrão 100"),
            optional("offset", "padrão 0"),
        ],
        build: |parameters| {
            Ok(ApiQuery::Main(MainQuery::Mobs {
                species: parameters.text("species"),
                page: parameters.page()?,
            }))
        },
    },
    Route {
        path: "/api/world",
        description: "Revisão, câmera, slots, filas, mirror, edições e estruturas",
        parameters: &[],
        build: |_| Ok(ApiQuery::World(WorldQuery::World)),
    },
    Route {
        path: "/api/chunks",
        description: "Contagem de chunks por estado e lista",
        parameters: &[
            optional("state", "generating, cached, renderable ou empty"),
            optional("limit", "0 a 1000, padrão 100"),
            optional("offset", "padrão 0"),
        ],
        build: |parameters| {
            Ok(ApiQuery::World(WorldQuery::Chunks {
                state: parameters.chunk_state("state")?,
                page: parameters.page()?,
            }))
        },
    },
    Route {
        path: "/api/chunk",
        description: "Um chunk pela coordenada de chunk",
        parameters: POSITION,
        build: |parameters| {
            Ok(ApiQuery::World(WorldQuery::Chunk {
                coordinate: parameters.position()?,
            }))
        },
    },
    Route {
        path: "/api/block",
        description: "Bloco e fluido na posição do mundo",
        parameters: &[
            required("x", "inteiro"),
            required("y", "inteiro"),
            required("z", "inteiro"),
            optional("load", "true pede o chunk ao mirror"),
        ],
        build: |parameters| {
            Ok(ApiQuery::World(WorldQuery::Block {
                position: parameters.position()?,
                load: parameters.flag("load")?,
            }))
        },
    },
    Route {
        path: "/api/structures",
        description: "Total, contagem por nome e handler e lista de estruturas",
        parameters: &[
            optional("name", "nome da estrutura"),
            optional("handler", "nome do handler"),
            optional("tag", "tag da estrutura"),
            optional("limit", "0 a 1000, padrão 100"),
            optional("offset", "padrão 0"),
        ],
        build: |parameters| {
            Ok(ApiQuery::World(WorldQuery::Structures {
                name: parameters.text("name"),
                handler: parameters.text("handler"),
                tag: parameters.text("tag"),
                page: parameters.page()?,
            }))
        },
    },
];

#[derive(Debug)]
pub(super) enum ApiQuery {
    Index,
    Main(MainQuery),
    World(WorldQuery),
}

struct Parameter {
    name: &'static str,
    required: bool,
    description: &'static str,
}

struct Route {
    path: &'static str,
    description: &'static str,
    parameters: &'static [Parameter],
    build: fn(&Parameters<'_>) -> Result<ApiQuery, ApiError>,
}

struct Parameters<'a>(&'a [(String, String)]);

impl Parameters<'_> {
    fn get(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(candidate, _)| candidate == name)
            .map(|(_, value)| value.as_str())
    }

    fn text(&self, name: &str) -> Option<String> {
        self.get(name).map(str::to_owned)
    }

    fn number<Number: FromStr>(&self, name: &str) -> Result<Option<Number>, ApiError> {
        self.get(name)
            .map(|value| value.parse().map_err(|_| invalid_parameter(name)))
            .transpose()
    }

    fn position(&self) -> Result<[i32; 3], ApiError> {
        let mut position = [0; 3];
        for (axis, name) in position.iter_mut().zip(["x", "y", "z"]) {
            *axis = self.number(name)?.ok_or_else(|| missing_parameter(name))?;
        }
        Ok(position)
    }

    fn page(&self) -> Result<Page, ApiError> {
        let limit = self.number("limit")?.unwrap_or(DEFAULT_LIMIT);
        if limit > MAX_LIMIT {
            return Err(invalid_parameter("limit"));
        }
        Ok(Page {
            limit,
            offset: self.number("offset")?.unwrap_or(0),
        })
    }

    fn flag(&self, name: &str) -> Result<bool, ApiError> {
        match self.get(name) {
            None | Some("false" | "0") => Ok(false),
            Some("true" | "1") => Ok(true),
            Some(_) => Err(invalid_parameter(name)),
        }
    }

    fn chunk_state(&self, name: &str) -> Result<Option<ChunkState>, ApiError> {
        match self.get(name) {
            None => Ok(None),
            Some("generating") => Ok(Some(ChunkState::Generating)),
            Some("cached") => Ok(Some(ChunkState::Cached)),
            Some("renderable") => Ok(Some(ChunkState::Renderable)),
            Some("empty") => Ok(Some(ChunkState::Empty)),
            Some(_) => Err(invalid_parameter(name)),
        }
    }
}

pub(super) fn resolve(request: &Request) -> Result<ApiQuery, ApiError> {
    let route = ROUTES
        .iter()
        .find(|route| route.path == request.path)
        .ok_or_else(|| ApiError::new(404, format!("Rota desconhecida: {}", request.path)))?;
    for (position, (name, _)) in request.parameters.iter().enumerate() {
        if !route
            .parameters
            .iter()
            .any(|parameter| parameter.name == name)
        {
            return Err(ApiError::bad_request(format!(
                "Parâmetro desconhecido: {name}"
            )));
        }
        if request.parameters[..position]
            .iter()
            .any(|(earlier, _)| earlier == name)
        {
            return Err(ApiError::bad_request(format!("Parâmetro repetido: {name}")));
        }
    }
    let parameters = Parameters(&request.parameters);
    if let Some(parameter) = route
        .parameters
        .iter()
        .find(|parameter| parameter.required && parameters.get(parameter.name).is_none())
    {
        return Err(missing_parameter(parameter.name));
    }
    (route.build)(&parameters)
}

pub(super) fn index() -> Value {
    let routes: Vec<Value> = ROUTES
        .iter()
        .map(|route| {
            let parameters: Vec<Value> = route
                .parameters
                .iter()
                .map(|parameter| {
                    json!({
                        "name": parameter.name,
                        "required": parameter.required,
                        "description": parameter.description,
                    })
                })
                .collect();
            json!({
                "path": route.path,
                "description": route.description,
                "parameters": parameters,
            })
        })
        .collect();
    json!({ "routes": routes })
}

const fn required(name: &'static str, description: &'static str) -> Parameter {
    Parameter {
        name,
        required: true,
        description,
    }
}

const fn optional(name: &'static str, description: &'static str) -> Parameter {
    Parameter {
        name,
        required: false,
        description,
    }
}

fn invalid_parameter(name: &str) -> ApiError {
    ApiError::bad_request(format!("Parâmetro inválido: {name}"))
}

fn missing_parameter(name: &str) -> ApiError {
    ApiError::bad_request(format!("Parâmetro obrigatório ausente: {name}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(path: &str, parameters: &[(&str, &str)]) -> Request {
        Request {
            path: path.to_owned(),
            parameters: parameters
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect(),
        }
    }

    fn error_of(path: &str, parameters: &[(&str, &str)]) -> ApiError {
        resolve(&request(path, parameters)).expect_err("esperado erro")
    }

    #[test]
    fn rejects_invalid_missing_unknown_and_repeated_parameters() {
        let cases: [(&str, &[(&str, &str)], &str); 7] = [
            ("/api/chunk", &[("x", "1"), ("y", "2")], "z"),
            ("/api/chunk", &[("x", "a"), ("y", "2"), ("z", "3")], "x"),
            (
                "/api/block",
                &[("x", "1"), ("y", "2147483648"), ("z", "3")],
                "y",
            ),
            ("/api/chunks", &[("limit", "1001")], "limit"),
            ("/api/chunks", &[("state", "cheio")], "state"),
            ("/api/status", &[("verbose", "1")], "verbose"),
            ("/api/mobs", &[("offset", "1"), ("offset", "2")], "offset"),
        ];
        for (path, parameters, name) in cases {
            let error = error_of(path, parameters);
            assert_eq!(error.status, 400, "{path}");
            assert!(error.message.ends_with(name), "{}", error.message);
        }
    }

    #[test]
    fn unknown_route_is_404() {
        assert_eq!(error_of("/api/nada", &[]).status, 404);
    }

    #[test]
    fn index_lists_every_route() {
        let listed = index()["routes"].as_array().expect("lista").len();
        assert_eq!(listed, ROUTES.len());
    }
}
