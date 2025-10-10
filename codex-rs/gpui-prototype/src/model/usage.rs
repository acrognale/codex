#[derive(Clone, Debug, Default, PartialEq)]
pub struct UsageSummary {
    pub usage_percent: f32,
    pub last_turn_tokens: u32,
    pub session_total_tokens: u32,
    pub context_remaining_percent: f32,
}

impl UsageSummary {
    pub fn with_usage_percent(mut self, value: f32) -> Self {
        self.usage_percent = value;
        self
    }

    pub fn with_last_turn_tokens(mut self, value: u32) -> Self {
        self.last_turn_tokens = value;
        self
    }

    pub fn with_session_total_tokens(mut self, value: u32) -> Self {
        self.session_total_tokens = value;
        self
    }

    pub fn with_context_remaining_percent(mut self, value: f32) -> Self {
        self.context_remaining_percent = value;
        self
    }
}
