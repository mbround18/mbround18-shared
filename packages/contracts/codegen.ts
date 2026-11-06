// graphql-codegen for @mbround18/contracts, and `defineCodegen` for sibling repos ("./codegen" subpath).
import type { CodegenConfig } from "@graphql-codegen/cli";

/** Where the schema and operations live, and the output directory (e.g. `src/generated`). */
export interface CodegenOptions {
  readonly schema: string;
  readonly documents: readonly string[];
  readonly out: string;
}

/** The fixed options of specs/012-ts-packages/contracts/contracts-package.md. */
const shared = {
  strictScalars: true,
  scalars: { DateTime: "string", UUID: "string", JSON: "unknown", BigInt: "number" },
  enumsAsTypes: true,
  useTypeImports: true,
  skipTypename: true,
  avoidOptionals: { field: true },
} as const;

/**
 * Two outputs: `<out>/schema.ts` (schema types) and `<out>/graphql.ts` (one typed
 * `<Op>Document` per operation, importing schema types from `./schema`).
 */
export function defineCodegen(opts: CodegenOptions): CodegenConfig {
  const out = opts.out.replace(/\/+$/, "");
  return {
    schema: opts.schema,
    documents: [...opts.documents],
    ignoreNoDocuments: true,
    config: shared,
    generates: {
      [`${out}/schema.ts`]: { plugins: ["typescript"] },
      [`${out}/graphql.ts`]: {
        plugins: ["typescript-operations", "typed-document-node"],
        config: { importSchemaTypesFrom: "./schema", namespacedImportName: "Types" },
      },
    },
  };
}

const config: CodegenConfig = defineCodegen({
  schema: "schema.graphql",
  documents: ["../../apps/example-web/src/**/*.graphql"],
  out: "src/generated",
});

export default config;
