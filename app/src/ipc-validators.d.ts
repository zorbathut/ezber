// The validators `vite.config.ts` compiles from `generated/schemas.json` at build time.
declare module "virtual:ipc-validators" {
  type Validate = {
    (data: unknown): boolean;
    errors?: readonly { instancePath: string; message?: string }[] | null;
  };
  export const validators: {
    readonly error: Validate;
    readonly responses: Readonly<Record<string, Validate | undefined>>;
  };
}
