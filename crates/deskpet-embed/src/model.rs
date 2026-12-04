//! 本地嵌入模型：bge-small-zh-v1.5（中文 BERT，24M 参数）。
//!
//! candle CPU 推理：加载本地模型目录（config.json + vocab.txt + model.safetensors，
//! 缺 safetensors 时回退 pytorch_model.bin），批量前向后取 `[CLS]` 位池化
//! （bge 系列的 pooling 即 CLS），再 L2 归一化。

use std::path::Path;

use candle_core::{DType, Device, Tensor};
use candle_nn::VarBuilder;
use candle_transformers::models::bert::{BertModel, Config};

use crate::tokenizer::WordPieceTokenizer;
use crate::{l2_normalize, EmbedError, Result};

/// 单条序列最大 token 数（标题很短，128 足够且推理更快；模型上限 512）。
pub const MAX_TOKENS: usize = 128;

fn model_err(e: impl std::fmt::Display) -> EmbedError {
    EmbedError::Model(e.to_string())
}

/// 已加载的本地嵌入模型（加载后可复用，线程安全）。
pub struct LocalModel {
    tokenizer: WordPieceTokenizer,
    model: BertModel,
    device: Device,
}

impl LocalModel {
    /// 从模型目录加载（文件不齐全时返回可读错误，不 panic）。
    pub fn load(dir: &Path) -> Result<Self> {
        let config_path = dir.join("config.json");
        let vocab_path = dir.join("vocab.txt");
        if !config_path.is_file() || !vocab_path.is_file() {
            return Err(EmbedError::Model("模型文件未下载".into()));
        }
        let device = Device::Cpu;
        let config: Config = serde_json::from_str(&std::fs::read_to_string(&config_path)?)
            .map_err(|e| EmbedError::Model(format!("config.json 解析失败：{e}")))?;
        let tokenizer = WordPieceTokenizer::from_vocab_file(&vocab_path, MAX_TOKENS)?;
        let vb = unsafe {
            let safetensors = dir.join("model.safetensors");
            if safetensors.is_file() {
                VarBuilder::from_mmaped_safetensors(&[safetensors], DType::F32, &device)
            } else {
                let pth = dir.join("pytorch_model.bin");
                if !pth.is_file() {
                    return Err(EmbedError::Model("模型权重文件缺失".into()));
                }
                VarBuilder::from_pth(pth, DType::F32, &device)
            }
        }
        .map_err(model_err)?;
        let model = BertModel::load(vb, &config).map_err(model_err)?;
        Ok(Self {
            tokenizer,
            model,
            device,
        })
    }

    /// 模型隐藏层维度（嵌入向量维度）。candle BertModel 不暴露 config，
    /// 以空跑一条短文本的首次嵌入长度为准。
    pub fn hidden_size(&self) -> Result<usize> {
        let v = self.embed_batch(&["维度探测".to_string()])?;
        Ok(v.first().map(Vec::len).unwrap_or(0))
    }

    /// 批量嵌入：CLS 池化 + L2 归一化；空输入返回空。
    pub fn embed_batch(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let (ids, mask) = self.tokenizer.encode_batch_padded(texts);
        let input_ids = Tensor::new(ids, &self.device).map_err(model_err)?;
        let token_type_ids = input_ids.zeros_like().map_err(model_err)?;
        let attention = Tensor::new(mask, &self.device).map_err(model_err)?;
        let output = self
            .model
            .forward(&input_ids, &token_type_ids, Some(&attention))
            .map_err(model_err)?;
        // (batch, seq, hidden) → CLS 位 (batch, 1, hidden) → (batch, hidden)
        let pooled = output
            .narrow(1, 0, 1)
            .and_then(|t| t.squeeze(1))
            .map_err(model_err)?;
        let rows: Vec<Vec<f32>> = pooled.to_vec2::<f32>().map_err(model_err)?;
        let mut out = Vec::with_capacity(rows.len());
        for mut v in rows {
            l2_normalize(&mut v);
            out.push(v);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_missing_dir_errors_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let err = match LocalModel::load(dir.path()) {
            Err(e) => e,
            Ok(_) => panic!("文件缺失时应返回错误"),
        };
        assert!(err.to_string().contains("未下载"), "实际: {err}");
    }
}
