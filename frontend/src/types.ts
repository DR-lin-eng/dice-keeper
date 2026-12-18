export type UserRole = 'owner' | 'admin' | 'keeper'
export interface User { id: string; username: string; display_name: string; role: UserRole; created_at: string }
export interface Group { id:string; name:string; external_id:string; transport_kind:'qq_official'|'one_bot11'; rule_pack:string; bot_enabled:boolean; recording_enabled:boolean; ai_enabled:boolean; requires_bot_mention:boolean; active_campaign_id?:string; active_campaign_name?:string; member_count:number; reply_profile_id?:string|null; reply_profile_name?:string|null }
export interface Campaign { id:string; group_id:string; group_name:string; group_external_id:string; name:string; rule_pack:string; status:'planned'|'active'|'archived'; secret_mode:boolean; started_at:string; reply_profile_id?:string|null; reply_profile_name?:string|null }
export interface Character { id:string; campaign_id:string; owner_identity_id?:string|null; owner_display_name?:string|null; owner_external_id?:string|null; owner_transport_kind?:string|null; owner_bot_id?:string|null; name:string; locked:boolean; current:boolean; values:Record<string,number|string>; revision:number }
export interface CampaignIdentity { id:string; display_name?:string|null; external_id:string; transport_kind:'qq_official'|'one_bot11'|'simulator'; bot_id:string; linked_user_id?:string|null }
export interface ChatMessageMedia { id:string; source_file:string; content_type:string }
export interface ChatMessage { id:string; campaign_id:string; sender_name:string; content:string; is_command:boolean; occurred_at:string; media?:ChatMessageMedia[] }
export interface ValueHistoryActor { id:string; display_name?:string|null; kind?:'web_user'|'qq_identity' }
export interface ValueHistory {
  id:string
  action:string
  character_id:string
  character_name:string
  before_value:unknown|null
  after_value:unknown|null
  occurred_at:string
  source?:'web'|'qq'|'ai'
  actor:ValueHistoryActor|null
}
export interface HiddenRollTerm { notation:string; faces:number; results:number[]; subtotal:number }
export interface HiddenRollResult { expression?:string; reason?:string; value?:number; terms?:HiddenRollTerm[] }
export interface HiddenRollLog {
  id:string
  campaign_id:string
  actor_identity_id?:string|null
  actor_name:string
  expression:string
  result:HiddenRollResult
  visibility:'keeper_only'
  algorithm:string
  created_at:string
}
export interface Suggestion { id:string; campaign_id:string; character_id:string; field:string; old_value:unknown; new_value:unknown; rationale:string; evidence:Array<{message_id:string;excerpt:string}>; status:'pending'|'applied'|'rejected'|'reverted'; created_at:string }
export interface Dashboard { groups:Group[]; active_campaigns:Campaign[]; pending_suggestions:number; connected_bots:number; messages_today:number }
export interface AiProfile { id:string; name:string; base_url:string; model:string; temperature:number; max_output_tokens:number; enabled:boolean }
export interface AuditEvent { id:string; action:string; resource_type:string; occurred_at:string; actor_id?:string }
export interface RulePack { id:string; name:string; supports_bonus_dice:boolean; fields:Array<{key:string;label:string;minimum:number;maximum:number;required:boolean}> }
export interface DeckEntry { id:string|null; deck_id:string; title:string; body:string; image_asset_id?:string|null; position:number; legacy?:boolean }
export interface Deck { id:string; campaign_id?:string|null; name:string; draw_mode:'with_replacement'|'without_replacement'; entry_count:number; entries:DeckEntry[] }
export type ReplyTemplateEventKind = 'coc_check'|'san_check'|'growth_check'|'character_rename'|'temporary_insanity'|'insanity_realtime'|'insanity_summary'|'permanent_insanity'|'hidden_roll'
export type ReplyTemplateLevel = 'critical'|'extreme'|'hard'|'regular'|'failure'|'fumble'|'success'|'triggered'|'avoided'|'renamed'|'symptom_1'|'symptom_2'|'symptom_3'|'symptom_4'|'symptom_5'|'symptom_6'|'symptom_7'|'symptom_8'|'symptom_9'|'symptom_10'|'permanent'|'private_result'|'delivered'|'delivery_failed'|'official_notice'
export interface ReplyProfile { id:string; name:string; description:string; enabled:boolean; is_default:boolean; created_at?:string; updated_at?:string; template_count?:number; enabled_template_count?:number; keyword_count?:number }
export interface ReplyTemplate { id:string; profile_id?:string|null; event_kind:ReplyTemplateEventKind; success_level:ReplyTemplateLevel; template_text:string; image_asset_id?:string|null; enabled:boolean; position:number; is_default:boolean; updated_at:string }
export interface ReplyTemplateLevelDefinition {
  id:ReplyTemplateLevel
  label:string
  variables?:string[]
  preview_values?:Record<string,string>
}
export interface ReplyTemplateEvent { id:ReplyTemplateEventKind; label:string; description:string; variables:string[]; levels:ReplyTemplateLevelDefinition[] }
export interface ReplyTemplateCollection { events:ReplyTemplateEvent[]; templates:ReplyTemplate[]; profiles?:ReplyProfile[]; selected_profile_id?:string }
export interface LibraryPackageKnowledge { title:string; aliases?:string[]; body_markdown:string; source_label:string|null }
export interface LibraryPackageDeckEntry { title:string; body:string; image_key?:string|null }
export interface LibraryPackageDeck { name:string; draw_mode:'with_replacement'|'without_replacement'; entries:LibraryPackageDeckEntry[] }
export interface LibraryPackageReplyTemplate { profile_name?:string|null; event_kind:string; success_level:string; template_text:string; image_key?:string|null; enabled:boolean; position:number }
export interface LibraryPackageKeywordReplyCandidate { content:string; image_key?:string|null; enabled:boolean; position:number }
export interface LibraryPackageKeywordReply { profile_name?:string|null; keyword:string; enabled:boolean; candidates:LibraryPackageKeywordReplyCandidate[] }
export interface LibraryPackageAnnouncement { title:string; body:string; active:boolean }
export interface LibraryPackageMedia { key:string; purpose:'deck_entry'|'reply_template'|'keyword_reply'; content_type:string; original_name:string; sha256:string; data_base64:string }
export interface LibraryPackage {
  kind:'dice_keeper_library'
  schema_version:1
  exported_at:string
  resources:{
    knowledge:LibraryPackageKnowledge[]
    decks:LibraryPackageDeck[]
    reply_templates:LibraryPackageReplyTemplate[]
    reply_profiles?:Array<{name:string;description?:string;enabled?:boolean}>
    keyword_replies?:LibraryPackageKeywordReply[]
    announcements:LibraryPackageAnnouncement[]
  }
  media:LibraryPackageMedia[]
}
export type LibraryImportConflictMode='skip_existing'|'copy'
export interface LibraryImportCount { imported:number; skipped:number }
export interface LibraryMediaImportCount { imported:number; reused:number }
export interface LibraryImportResult {
  knowledge:LibraryImportCount
  decks:LibraryImportCount
  deck_entries:LibraryImportCount
  reply_profiles?:LibraryImportCount
  reply_templates:LibraryImportCount
  keyword_replies:LibraryImportCount
  keyword_reply_candidates:LibraryImportCount
  announcements:LibraryImportCount
  media:LibraryMediaImportCount
}
export interface KeywordReplyCandidate { id:string; keyword_reply_id:string; content:string; image_asset_id?:string|null; enabled:boolean; position:number; created_at?:string; updated_at?:string }
export interface KeywordReply { id:string; keyword:string; enabled:boolean; profile_id?:string|null; profile_name?:string|null; candidates:KeywordReplyCandidate[]; created_at?:string; updated_at?:string }
export type BotConnectionKind = 'qq_official'|'one_bot11'
export type BotConnectorMode = 'managed_personal_qq'|'external_onebot'
export interface BotConnectionCapabilities {
  receives_all_group_messages?:boolean
  requested_all_group_messages?:boolean
  requires_bot_mention?:boolean
  [key:string]:unknown
}
export interface BotConnectionConfig {
  self_id?:string
  nickname?:string
  account_name?:string
  connector_mode?:BotConnectorMode
  managed?:boolean
  runtime_state?:string
  [key:string]:unknown
}
export interface BotConnection {
  id:string
  name:string
  kind:BotConnectionKind
  enabled:boolean
  status?:string
  capabilities?:BotConnectionCapabilities
  config?:BotConnectionConfig
  last_seen_at?:string|null
  created_at?:string
}
export interface PersonalQqRuntimeStatus {
  available:boolean
  can_add?:boolean
  capacity?:number
  used?:number
  slots?:string[]
  deployment?:'windows_portable'|'docker'|'unavailable'
  component?:string
  component_version?:string
  connection_id?:string
  slot?:string
  state:string
  message:string
  qrcode_available:boolean
  qrcode_updated_at?:string|number|null
  updated_at?:string|number|null
}
export interface GroupSyncCandidate { external_id:string; name:string; member_count:number|null; transport_kind:'qq_official'|'one_bot11'; source:string; last_seen_at:string; already_imported:boolean; imported_group_id:string|null }
export interface GroupSyncPreview {
  connection:{id:string;name:string;kind:'qq_official'|'one_bot11'}
  capability:{mode:'live_list'|'observed_only';message:string}
  candidates:GroupSyncCandidate[]
}
export interface GroupSyncImportResult { connection_id:string; transport_kind:'qq_official'|'one_bot11'; imported:Array<{id:string;name:string;external_id:string;transport_kind:'qq_official'|'one_bot11';rule_pack:string}>; skipped_existing:string[]; skipped_missing:string[] }
