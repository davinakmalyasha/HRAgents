export interface Fad {
  min_gpa_centi?: number | null;
  required_majors?: string[];
  min_experience_months?: number;
  min_accreditation?: string;
}

export interface Job {
  id: string;
  title: string;
  org_unit?: string;
  location?: string;
  employment_type?: string;
  description?: string;
  expires_on?: string;
  fad?: Fad | null;
  requirements?: string[];
  [key: string]: unknown;
}

export interface Profile {
  full_name: string;
  email: string;
  phone: string;
  major: string;
  university: string;
  accreditation: string;
  gpa: number | null;
  experience_months: number;
  address: string;
  headline: string;
}

export type ProfileKey = keyof Profile;

export interface Account {
  id?: string;
  email: string;
  full_name?: string;
  profile: Profile;
}

export interface LatestApplication {
  external_id: string;
  job_title?: string;
  submitted_at?: string;
  has_psikotes?: boolean;
}

export interface Overview {
  profile_completeness_pct?: number;
  applications_total?: number;
  psikotes_done?: number;
  psikotes_pending?: number;
  latest_application?: LatestApplication | null;
  profile?: Profile;
}

export interface PsikotesSummary {
  dominant_bucket?: string;
  aptitude_bp?: number;
  passed_standard?: boolean;
}

export interface MyApplication {
  external_id: string;
  job_id?: string;
  job_title?: string;
  submitted_at?: string;
  has_psikotes?: boolean;
  psikotes?: (PsikotesSummary & Record<string, unknown>) | null;
}

export interface CvExtractResult {
  parser?: string;
  char_count?: number;
  cv_text: string;
  fields: Partial<Profile>;
}

export interface ProfilePayload {
  full_name: string;
  email: string;
  phone: string;
  major: string;
  university: string;
  accreditation: string;
  gpa: number | null;
  experience_months: number;
  address: string;
  headline: string;
}

export interface ApplyPayload {
  job_id: string;
  full_name: string;
  email: string;
  phone: string;
  major: string;
  university: string;
  accreditation: string;
  gpa: number | null;
  experience_months: number;
  address: string;
  headline: string;
  source: string;
  cv_filename: string;
  cv_text: string;
  consent: true;
}

export interface ApplyResult {
  id?: string;
  external_id?: string;
  screening_id?: string;
  account_linked?: boolean;
  [key: string]: unknown;
}
