use crate::config::Config;

/// Tipe pertanyaan untuk routing
#[derive(Debug, Clone, PartialEq)]
pub enum QuestionType {
    /// Tanyakan sederhana, faktanya, ringkasan
    Factual,
    /// Perencanaan, strategi, pemecahan masalah kompleks
    Planning,
    /// Pemrograman, code review
    Code,
    /// Matematika, logika
    Math,
    /// Kreatif, tarot, cerita
    Creative,
    /// Klasifikasi, sentimen
    Classification,
}

impl std::fmt::Display for QuestionType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            QuestionType::Factual => write!(f, "faktual"),
            QuestionType::Planning => write!(f, "perencanaan"),
            QuestionType::Code => write!(f, "code"),
            QuestionType::Math => write!(f, "matematika"),
            QuestionType::Creative => write!(f, "kreatif"),
            QuestionType::Classification => write!(f, "klasifikasi"),
        }
    }
}

/// Routing model berdasarkan jenis pertanyaan
pub struct ModelRouter {
    config: Config,
}

impl ModelRouter {
    pub fn new(config: Config) -> Self {
        Self { config }
    }

    /// Klasifikasi jenis pertanyaan pengguna
    pub fn classify_question(&self, question: &str) -> QuestionType {
        let q_lower = question.to_lowercase();
        
        // Cek kode/programming
        if q_lower.contains("code") 
            || q_lower.contains("program")
            || q_lower.contains("function")
            || q_lower.contains("debug")
        {
            return QuestionType::Code;
        }
        
        // Cek matematika
        if q_lower.contains("hitung") 
            || q_lower.contains("matematika")
            || q_lower.contains("+")
            || q_lower.contains("-")
            || q_lower.contains("x =")
        {
            return QuestionType::Math;
        }
        
        // Cek perencanaan/strategi
        if q_lower.contains("plan") 
            || q_lower.contains("strategi")
            || q_lower.contains("tahap")
            || q_lower.contains("langkah")
        {
            return QuestionType::Planning;
        }
        
        // Cek klasifikasi/sentimen
        if q_lower.contains("klasifikasikan") 
            || q_lower.contains("sentimen")
            || q_lower.contains("kategori")
        {
            return QuestionType::Classification;
        }
        
        // Default: faktual/kreatif
        if q_lower.contains("cerita") 
            || q_lower.contains("tarot")
            || q_lower.contains("kalimat")
        {
            return QuestionType::Creative;
        }
        
        QuestionType::Factual
    }

    /// Pilih model berdasarkan jenis pertanyaan
    pub fn select_model(&self, question_type: &QuestionType) -> &str {
        match question_type {
            QuestionType::Factual
            | QuestionType::Classification
            | QuestionType::Creative => &self.config.cheap_model,
            
            QuestionType::Planning
            | QuestionType::Code
            | QuestionType::Math => &self.config.main_model,
        }
    }

    /// Override model dengan /command
    pub fn override_model(&self, current: &str, requested: &str) -> String {
        // Validasi apakah model yang diminta ada di config
        let valid_models = [&self.config.main_model, &self.config.cheap_model];
        
        if valid_models.iter().any(|m| m.as_str() == requested) {
            requested.to_string()
        } else {
            // Fallback ke main model jika nama salah
            current.to_string()
        }
    }

    /// Dapatkan info routing
    pub fn get_routing_info(&self, question: &str) -> (QuestionType, String) {
        let q_type = self.classify_question(question);
        let model = self.select_model(&q_type);
        (q_type, model.to_string())
    }
}