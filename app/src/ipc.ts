// The IPC boundary: every command goes through `ipcCreate`'s runner, which checks the response (or the error) against the JSON Schema generated from the Rust DTOs before anything downstream sees it.

import { validators } from "virtual:ipc-validators";
import type { CommandName, Commands, ErrorReport } from "./generated/ipc";

/** Tauri's `invoke`, or a fake of it. */
export type Invoke = (command: string, args: Record<string, unknown>) => Promise<unknown>;

/** Runs a command and resolves with its checked response. */
export type CommandRun = <K extends CommandName>(name: K, request: Commands[K]["request"]) => Promise<Commands[K]["response"]>;

/** A command the core or the app refused, with the report it gave. */
export class ErrorCommand extends Error {
  readonly command: CommandName;
  readonly report: ErrorReport;

  constructor(command: CommandName, report: ErrorReport) {
    super(report.message);
    this.name = "ErrorCommand";
    this.command = command;
    this.report = report;
  }
}

/** A response or error that breaks the contract: a bug on one side of the boundary or the other. */
export class ErrorBoundary extends Error {
  constructor(message: string, options?: ErrorOptions) {
    super(message, options);
    this.name = "ErrorBoundary";
  }
}

function validationText(errors: readonly { instancePath: string; message?: string }[] | null | undefined): string {
  if (!errors || errors.length === 0) {
    return "no detail";
  }
  return errors.map((error) => `${error.instancePath || "(root)"} ${error.message ?? "is invalid"}`).join("; ");
}

function rejection(command: CommandName, thrown: unknown): Error {
  if (validators.error(thrown)) {
    // Checked against the ErrorReport schema just above.
    return new ErrorCommand(command, thrown as ErrorReport);
  }
  return new ErrorBoundary(`${command} failed with something other than an error report: ${JSON.stringify(thrown) ?? String(thrown)}`, { cause: thrown });
}

export function ipcCreate(invoke: Invoke): CommandRun {
  return async <K extends CommandName>(name: K, request: Commands[K]["request"]): Promise<Commands[K]["response"]> => {
    const validate = validators.responses[name];
    if (validate === undefined) {
      throw new ErrorBoundary(`there is no response schema for the command ${name}`);
    }
    let response: unknown;
    try {
      response = await invoke(name, { request });
    } catch (thrown) {
      throw rejection(name, thrown);
    }
    if (!validate(response)) {
      throw new ErrorBoundary(`${name} returned a malformed response: ${validationText(validate.errors)}`);
    }
    // Checked against the command's response schema just above.
    return response as Commands[K]["response"];
  };
}

/** A failure as one line for the user. */
export function errorText(error: unknown): string {
  if (error instanceof ErrorCommand) {
    return error.report.kind === "user" ? error.report.message : `${error.report.message} (${error.report.kind} error, ${error.report.code})`;
  }
  if (error instanceof Error) {
    return `${error.name}: ${error.message}`;
  }
  return String(error);
}
