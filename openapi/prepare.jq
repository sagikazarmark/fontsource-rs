# Extract only the inline JSON models we consume. Even in types mode, passing
# operations to oas3-gen would generate reqwest-specific response decoders.
def body(route):
  .paths[route].get.responses["200"].content["application/json"].schema
  // error("missing JSON response schema for " + route);

def variant:
  .properties.variants.additionalProperties.additionalProperties.additionalProperties;

{
  openapi, info, paths: {},
  components: {schemas: {
    FontSummary: body("/v1/fonts").items,
    FontVariant: (body("/v1/fonts/{id}") | variant),
    FontDetails: (body("/v1/fonts/{id}") | variant = {"$ref": "#/components/schemas/FontVariant"}),
    PackageVersions: body("/v1/packages").additionalProperties,
    PackageOutput: body("/v1/packages/{id}/{kind}/{version}")
  }}
}
# New styles, categories or providers must not break the entire catalog.
| (.components.schemas.FontSummary, .components.schemas.FontDetails) |=
    del(.properties.styles.items.enum, .properties.category.enum, .properties.type.enum)
# V6 advertises WOFF2 alone; older responses also include WOFF and TTF.
| .components.schemas.FontVariant.properties.url.required -= ["woff", "ttf"]
| del(.components.schemas.PackageVersions.additionalProperties,
      .components.schemas.PackageOutput.properties.metadata.additionalProperties,
      .components.schemas.PackageOutput.properties.metadata.properties.category.enum)
