export type PolygraphStatus = "Green" | "Yellow" | "Orange" | "Red";

export interface FormulaNode {
  type:
    | "ForAll"
    | "Exists"
    | "Implies"
    | "And"
    | "Or"
    | "Not"
    | "PredicateCall";
  vars?: string[];
  body?: FormulaNode;
  premise?: FormulaNode;
  conclusion?: FormulaNode;
  operands?: FormulaNode[];
  operand?: FormulaNode;
  name?: string;
  args?: string[];
}

export interface AssertionItem {
  id: string;
  text: string;
  formula: FormulaNode;
  is_implicit_assumption: boolean;
}

export interface VerificationReport {
  status: PolygraphStatus;
  summary: string;
  conflicting_ids: string[];
  conflicting_texts: string[];
  model_dump: string | null;
  ambiguities: string[];
}

export interface LlmConfig {
  endpoint: string;
  model: string;
}

export interface LocalModelInfo {
  name: string;
  size_bytes: number;
  parameter_size: string | null;
}

export interface EmbeddedLlmStatus {
  running: boolean;
  endpoint: string;
  model_path: string | null;
}

export interface AudioLevelPayload {
  level: number;
  is_speech: boolean;
}

export interface AudioStatusPayload {
  active: boolean;
  message: string;
}

export interface StatementVerifiedEvent {
  transcript: string;
  report: VerificationReport;
  assertions: AssertionItem[];
}
