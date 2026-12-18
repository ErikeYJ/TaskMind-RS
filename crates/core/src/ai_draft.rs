use crate::models::AiTaskExtraction;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AiDraftForm {
    pub title: String,
    pub project_id: String,
    pub client: String,
    pub content: String,
    pub notes: String,
    pub due_date: String,
    pub due_time: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiFormField {
    Title,
    Client,
    Content,
    Notes,
    DueDate,
    DueTime,
}

impl AiFormField {
    pub const ALL: [AiFormField; 6] = [
        AiFormField::Title,
        AiFormField::Client,
        AiFormField::Content,
        AiFormField::Notes,
        AiFormField::DueDate,
        AiFormField::DueTime,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Title => "任务名称",
            Self::Client => "客户 / 来源",
            Self::Content => "任务内容",
            Self::Notes => "备注",
            Self::DueDate => "截止日期",
            Self::DueTime => "截止时间",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AiEditedFields {
    pub title: bool,
    pub client: bool,
    pub content: bool,
    pub notes: bool,
    pub due_date: bool,
    pub due_time: bool,
}

impl AiEditedFields {
    pub fn is_edited(&self, field: AiFormField) -> bool {
        match field {
            AiFormField::Title => self.title,
            AiFormField::Client => self.client,
            AiFormField::Content => self.content,
            AiFormField::Notes => self.notes,
            AiFormField::DueDate => self.due_date,
            AiFormField::DueTime => self.due_time,
        }
    }

    pub fn mark(&mut self, field: AiFormField) {
        match field {
            AiFormField::Title => self.title = true,
            AiFormField::Client => self.client = true,
            AiFormField::Content => self.content = true,
            AiFormField::Notes => self.notes = true,
            AiFormField::DueDate => self.due_date = true,
            AiFormField::DueTime => self.due_time = true,
        }
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

pub fn merge_ai_into_form(
    current: &AiDraftForm,
    data: &AiTaskExtraction,
    edited: &AiEditedFields,
) -> (AiDraftForm, Vec<AiFormField>) {
    let mut next = current.clone();
    let mut skipped = Vec::new();

    for field in AiFormField::ALL {
        if edited.is_edited(field) {
            skipped.push(field);
            continue;
        }
        match field {
            AiFormField::Title => {
                if !data.title.is_empty() {
                    next.title = data.title.clone();
                }
            }
            AiFormField::Client => {
                if let Some(client) = &data.client {
                    next.client = client.clone();
                }
            }
            AiFormField::Content => {
                if !data.content.is_empty() {
                    next.content = data.content.clone();
                }
            }
            AiFormField::Notes => {
                if !data.notes.is_empty() {
                    next.notes = data.notes.clone();
                }
            }
            AiFormField::DueDate => {
                if let Some(date) = &data.due_date {
                    next.due_date = date.clone();
                }
            }
            AiFormField::DueTime => {
                if let Some(time) = &data.due_time {
                    next.due_time = time.clone();
                }
            }
        }
    }

    (next, skipped)
}

pub fn apply_ai_override(current: &AiDraftForm, data: &AiTaskExtraction) -> AiDraftForm {
    AiDraftForm {
        title: if data.title.is_empty() {
            current.title.clone()
        } else {
            data.title.clone()
        },
        project_id: current.project_id.clone(),
        client: data.client.clone().unwrap_or_else(|| current.client.clone()),
        content: if data.content.is_empty() {
            current.content.clone()
        } else {
            data.content.clone()
        },
        notes: if data.notes.is_empty() {
            current.notes.clone()
        } else {
            data.notes.clone()
        },
        due_date: data.due_date.clone().unwrap_or_else(|| current.due_date.clone()),
        due_time: data.due_time.clone().unwrap_or_else(|| current.due_time.clone()),
    }
}
