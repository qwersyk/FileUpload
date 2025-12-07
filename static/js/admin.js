// Admin Dashboard JavaScript

let currentEditSessionId = null;

// Create Session Modal
function showCreateModal() {
    currentEditSessionId = null;
    document.getElementById('createModal').classList.add('active');
    document.querySelector('#createModal h2').innerHTML = '<i class="fas fa-plus-circle"></i> Create New Session';
    document.querySelector('#createModal button[type="submit"]').innerHTML = '<i class="fas fa-check"></i> Create Session';
}

function hideCreateModal() {
    document.getElementById('createModal').classList.remove('active');
    document.getElementById('createSessionForm').reset();
    document.getElementById('custom_code').readOnly = false;
    document.getElementById('pin_code').placeholder = 'Optional PIN';
    currentEditSessionId = null;
}

// Edit Session Modal
async function editSession(sessionId) {
    currentEditSessionId = sessionId;
    
    try {
        // Fetch session data from server
        const response = await fetch(`/admin/session/${sessionId}/get`);
        const result = await response.json();
        
        if (!result.success) {
            showNotification('Failed to load session data', 'error');
            return;
        }
        
        const session = result.session;
        
        // Fill the form with session data
        document.getElementById('custom_name').value = session.custom_name || '';
        document.getElementById('custom_code').value = session.short_code;
        document.getElementById('custom_code').readOnly = true;
        document.getElementById('allowed_file_types').value = session.allowed_file_types;
        document.getElementById('expires_hours').value = session.expires_hours || '';
        document.getElementById('max_files').value = session.max_files || '';
        document.getElementById('max_size_mb').value = session.max_size_mb || '';
        document.getElementById('max_downloads').value = session.max_downloads || '';
        document.getElementById('admin_only').checked = session.admin_only;
        
        // Clear PIN field but show a note if PIN exists
        document.getElementById('pin_code').value = '';
        if (session.has_pin) {
            document.getElementById('pin_code').placeholder = 'Leave empty to keep current PIN';
        } else {
            document.getElementById('pin_code').placeholder = 'Optional PIN';
        }
        
        // Show modal
        document.getElementById('createModal').classList.add('active');
        document.querySelector('#createModal h2').innerHTML = '<i class="fas fa-edit"></i> Edit Session';
        document.querySelector('#createModal button[type="submit"]').innerHTML = '<i class="fas fa-save"></i> Save Changes';
    } catch (error) {
        showNotification('Network error', 'error');
    }
}

// QR Modal
function showQR(code) {
    const modal = document.getElementById('qrModal');
    const img = document.getElementById('qrImage');
    const url = document.getElementById('qrURL');
    const fullURL = `${window.location.origin}/${code}`;
    
    img.src = `/${code}/qr`;
    url.textContent = fullURL;
    modal.classList.add('active');
}

function hideQRModal() {
    document.getElementById('qrModal').classList.remove('active');
}

// Close modals on outside click
window.addEventListener('click', (e) => {
    if (e.target.classList.contains('modal')) {
        e.target.classList.remove('active');
    }
});

// Create/Edit Session Form
document.getElementById('createSessionForm').addEventListener('submit', async (e) => {
    e.preventDefault();
    
    const formData = new FormData(e.target);
    const data = {};
    
    formData.forEach((value, key) => {
        if (value !== '') {
            if (key === 'admin_only') {
                data[key] = true;
            } else if (['expires_hours', 'max_files', 'max_size_mb', 'max_downloads'].includes(key)) {
                data[key] = parseInt(value);
            } else {
                data[key] = value;
            }
        }
    });
    
    try {
        const endpoint = currentEditSessionId 
            ? `/admin/session/${currentEditSessionId}/edit`
            : '/admin/session/create';
        
        const response = await fetch(endpoint, {
            method: 'POST',
            headers: {
                'Content-Type': 'application/json'
            },
            body: JSON.stringify(data)
        });
        
        const result = await response.json();
        
        if (result.success) {
            const action = currentEditSessionId ? 'updated' : 'created';
            showNotification(`Session ${action} successfully!`, 'success');
            hideCreateModal();
            setTimeout(() => location.reload(), 1000);
        } else {
            showNotification(result.error || `Failed to ${currentEditSessionId ? 'update' : 'create'} session`, 'error');
        }
    } catch (error) {
        showNotification('Network error', 'error');
    }
});

// Copy URL
function copyURL(url) {
    copyToClipboard(url);
}

// Toggle Session
async function toggleSession(sessionId) {
    try {
        const response = await fetch(`/admin/session/${sessionId}/toggle`, {
            method: 'POST'
        });
        
        const result = await response.json();
        
        if (result.success) {
            showNotification('Session status updated', 'success');
            setTimeout(() => location.reload(), 500);
        } else {
            showNotification('Failed to update session', 'error');
        }
    } catch (error) {
        showNotification('Network error', 'error');
    }
}

// Delete Session
async function deleteSession(sessionId) {
    if (!confirm('Are you sure you want to delete this session? All files will be deleted.')) {
        return;
    }
    
    try {
        const response = await fetch(`/admin/session/${sessionId}/delete`, {
            method: 'POST'
        });
        
        const result = await response.json();
        
        if (result.success) {
            showNotification('Session deleted', 'success');
            setTimeout(() => location.reload(), 500);
        } else {
            showNotification('Failed to delete session', 'error');
        }
    } catch (error) {
        showNotification('Network error', 'error');
    }
}

// Delete Upload
async function deleteUpload(uploadId) {
    if (!confirm('Are you sure you want to delete this file?')) {
        return;
    }
    
    try {
        const response = await fetch(`/admin/upload/${uploadId}/delete`, {
            method: 'POST'
        });
        
        const result = await response.json();
        
        if (result.success) {
            showNotification('File deleted', 'success');
            setTimeout(() => location.reload(), 500);
        } else {
            showNotification('Failed to delete file', 'error');
        }
    } catch (error) {
        showNotification('Network error', 'error');
    }
}
