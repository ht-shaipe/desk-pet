import type { Component } from "vue";
import {
  Coin,
  Connection,
  CreditCard,
  Link,
  Memo,
  Monitor,
} from "@element-plus/icons-vue";

/** 密码条目类型注册表：字段由类型驱动，对话框与列表渲染共用。
 *  - col 字段读写 PasswordEntry 同名列（username/password/url/notes）
 *  - extra 字段读写 extra JSON 对象键（明文）
 *  - secrets 字段读写 secrets 对象键（AES-256-GCM 加密落库，复制自动清剪贴板）
 */

export type PwdFieldTarget = "col" | "extra" | "secrets";

export interface PwdField {
  key: string;
  target: PwdFieldTarget;
  labelKey: string;
  /** 敏感字段：show-password 输入 + 列表掩码 + 复制走自动清通道 */
  secret?: boolean;
  type?: "text" | "password" | "select";
  options?: string[];
  /** 挂密码生成器按钮（仅 secret 文本字段） */
  generator?: boolean;
  /** 对话框栅格跨度：half 表示与相邻短字段并排；缺省独占整行（主机 / 网址 / 密码等长字段） */
  span?: "half";
}

export interface PwdKind {
  key: string;
  icon: Component;
  labelKey: string;
  /** 编辑对话框字段顺序（notes 恒为底部通用 textarea，不入列表） */
  fields: PwdField[];
  /** 行内主复制按钮取值来源 */
  primarySecret: { target: "col" | "secrets"; key: string };
  /** 主复制按钮 tooltip 的 i18n key */
  copyLabelKey: string;
}

/** 数据库类型下拉选项（专有名词，不走 i18n）。 */
export const DB_TYPE_OPTIONS = [
  "MySQL",
  "PostgreSQL",
  "Redis",
  "MongoDB",
  "SQL Server",
  "SQLite",
  "Other",
];

/** WiFi 加密方式下拉选项（专有名词，不走 i18n）。 */
export const WIFI_SECURITY_OPTIONS = ["WPA2", "WPA3", "WPA2/WPA3", "WEP", "Open"];

const PASSWORD_FIELD: PwdField = {
  key: "password",
  target: "col",
  labelKey: "passwords.fieldPassword",
  secret: true,
  type: "password",
  generator: true,
};

const USERNAME_FIELD: PwdField = {
  key: "username",
  target: "col",
  labelKey: "passwords.fieldUsername",
};

export const PASSWORD_KINDS: PwdKind[] = [
  {
    key: "website",
    icon: Link,
    labelKey: "passwords.kinds.website",
    fields: [
      USERNAME_FIELD,
      PASSWORD_FIELD,
      { key: "url", target: "col", labelKey: "passwords.fieldUrl" },
    ],
    primarySecret: { target: "col", key: "password" },
    copyLabelKey: "passwords.copyPwd",
  },
  {
    key: "server",
    icon: Monitor,
    labelKey: "passwords.kinds.server",
    fields: [
      { key: "host", target: "extra", labelKey: "passwords.fHost" },
      { key: "port", target: "extra", labelKey: "passwords.fPort", span: "half" },
      USERNAME_FIELD,
      PASSWORD_FIELD,
    ],
    primarySecret: { target: "col", key: "password" },
    copyLabelKey: "passwords.copyPwd",
  },
  {
    key: "database",
    icon: Coin,
    labelKey: "passwords.kinds.database",
    fields: [
      {
        key: "db_type",
        target: "extra",
        labelKey: "passwords.fDbType",
        type: "select",
        options: DB_TYPE_OPTIONS,
      },
      { key: "host", target: "extra", labelKey: "passwords.fHost" },
      { key: "port", target: "extra", labelKey: "passwords.fPort", span: "half" },
      { key: "db_name", target: "extra", labelKey: "passwords.fDbName" },
      USERNAME_FIELD,
      PASSWORD_FIELD,
    ],
    primarySecret: { target: "col", key: "password" },
    copyLabelKey: "passwords.copyPwd",
  },
  {
    key: "payment",
    icon: CreditCard,
    labelKey: "passwords.kinds.payment",
    fields: [
      { key: "issuer", target: "extra", labelKey: "passwords.fIssuer" },
      { key: "holder", target: "extra", labelKey: "passwords.fHolder" },
      {
        key: "card_number",
        target: "secrets",
        labelKey: "passwords.fCardNumber",
        secret: true,
        type: "password",
      },
      { key: "expiry", target: "extra", labelKey: "passwords.fExpiry", span: "half" },
      {
        key: "cvv",
        target: "secrets",
        labelKey: "passwords.fCvv",
        secret: true,
        type: "password",
        span: "half",
      },
    ],
    primarySecret: { target: "secrets", key: "card_number" },
    copyLabelKey: "passwords.copyCard",
  },
  {
    key: "note",
    icon: Memo,
    labelKey: "passwords.kinds.note",
    fields: [
      {
        key: "password",
        target: "col",
        labelKey: "passwords.fSecretContent",
        secret: true,
        type: "password",
      },
    ],
    primarySecret: { target: "col", key: "password" },
    copyLabelKey: "passwords.copySecret",
  },
  {
    key: "wifi",
    icon: Connection,
    labelKey: "passwords.kinds.wifi",
    fields: [
      { key: "ssid", target: "extra", labelKey: "passwords.fSsid" },
      {
        key: "security",
        target: "extra",
        labelKey: "passwords.fSecurity",
        type: "select",
        options: WIFI_SECURITY_OPTIONS,
        span: "half",
      },
      PASSWORD_FIELD,
    ],
    primarySecret: { target: "col", key: "password" },
    copyLabelKey: "passwords.copyPwd",
  },
];

/** 按类型 key 取注册表项，未知类型（含旧数据空串）回退 website。 */
export function pwdKindOf(kind: string): PwdKind {
  return PASSWORD_KINDS.find((k) => k.key === kind) ?? PASSWORD_KINDS[0];
}
