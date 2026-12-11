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

export interface DietSearchQuery {
  any: string;
  speaker: string;
  nameOfHouse: string;
  nameOfMeeting: string;
  from: string;
  until: string;
  maximumRecords?: number;
  startRecord?: number;
}

export interface DietSpeech {
  speechId: string;
  issueId: string;
  session: number | null;
  nameOfHouse: string;
  nameOfMeeting: string;
  issue: string;
  date: string;
  speechOrder: number;
  speaker: string;
  speakerGroup: string | null;
  speakerPosition: string | null;
  speech: string;
  speechUrl: string;
  meetingUrl: string;
}

export interface DietSearchResponse {
  totalRecords: number;
  returnedRecords: number;
  startRecord: number;
  nextRecordPosition: number | null;
  speeches: DietSpeech[];
}

export interface StatusCounts {
  green: number;
  yellow: number;
  orange: number;
  red: number;
  errors: number;
}

export interface SpeakerStats {
  speaker: string;
  speakerGroup: string | null;
  total: number;
  counts: StatusCounts;
  conflictCount: number;
  ambiguityCount: number;
}

export interface MeetingStats {
  issueId: string;
  date: string;
  nameOfHouse: string;
  nameOfMeeting: string;
  issue: string;
  meetingUrl: string;
  total: number;
  counts: StatusCounts;
  conflictCount: number;
}

export interface DietSpeechAnalysisResult {
  speech: DietSpeech;
  report: VerificationReport | null;
  assertions: AssertionItem[];
  error: string | null;
}

export interface DietAnalysisSummary {
  totalRequested: number;
  totalAnalyzed: number;
  cancelled: boolean;
  counts: StatusCounts;
  speakerStats: SpeakerStats[];
  meetingStats: MeetingStats[];
  results: DietSpeechAnalysisResult[];
}

export interface DietAnalysisProgressEvent {
  completed: number;
  total: number;
  latestResult: DietSpeechAnalysisResult;
  counts: StatusCounts;
}
