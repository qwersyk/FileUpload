// AJAX Helper Functions

// Handle login form submission
function handleLoginSubmit(event) {
    event.preventDefault();
    
    const form = event.target;
    const formData = new FormData(form);
    const data = {
        username: formData.get('username'),
        password: formData.get('password')
    };
    
    fetch('/login', {
        method: 'POST',
        headers: {
            'Content-Type': 'application/json',
            'X-Requested-With': 'XMLHttpRequest'
        },
        body: JSON.stringify(data)
    })
    .then(response => response.json())
    .then(data => {
        if (data.success) {
            router.navigate(data.redirect);
        } else {
            showNotification(data.error || 'Login failed', 'error');
        }
    })
    .catch(error => {
        console.error('Error:', error);
        showNotification('Login failed', 'error');
    });
}

// Handle logout
function handleLogout(event) {
    event.preventDefault();
    
    fetch('/logout', {
        method: 'GET',
        headers: {
            'X-Requested-With': 'XMLHttpRequest'
        }
    })
    .then(response => response.json())
    .then(data => {
        if (data.success) {
            router.navigate(data.redirect);
        }
    })
    .catch(error => {
        console.error('Error:', error);
        window.location.href = '/logout';
    });
}

// Handle file upload
function handleUpload(event, code) {
    event.preventDefault();
    
    const form = event.target;
    const formData = new FormData(form);
    
    // Determine upload type
    const activeTab = document.querySelector('.tab-btn.active').textContent.trim().toLowerCase();
    formData.append('type', activeTab === 'file' ? 'file' : activeTab === 'url' ? 'url' : 'text');
    
    const progressBar = document.getElementById('uploadProgress');
    const progressFill = progressBar?.querySelector('.progress-fill');
    
    if (progressBar) {
        progressBar.style.display = 'block';
    }
    
    const xhr = new XMLHttpRequest();
    
    // Upload progress
    xhr.upload.addEventListener('progress', (e) => {
        if (e.lengthComputable && progressFill) {
            const percent = (e.loaded / e.total) * 100;
            progressFill.style.width = percent + '%';
        }
    });
    
    xhr.addEventListener('load', () => {
        if (progressBar) {
            progressBar.style.display = 'none';
        }
        
        if (xhr.status === 200) {
            const data = JSON.parse(xhr.responseText);
            if (data.success) {
                showNotification('Upload successful!', 'success');
                form.reset();
                // Reload upload page to show new file
                router.handleRoute(window.location.pathname, true);
            } else {
                showNotification(data.error || 'Upload failed', 'error');
            }
        } else {
            const data = JSON.parse(xhr.responseText);
            showNotification(data.error || 'Upload failed', 'error');
        }
    });
    
    xhr.addEventListener('error', () => {
        if (progressBar) {
            progressBar.style.display = 'none';
        }
        showNotification('Upload failed', 'error');
    });
    
    xhr.open('POST', `/${code}/upload`);
    xhr.send(formData);
}

// Switch upload tabs
function switchTab(tabName) {
    // Update tab buttons
    document.querySelectorAll('.tab-btn').forEach(btn => {
        btn.classList.remove('active');
    });
    event.target.closest('.tab-btn').classList.add('active');
    
    // Update tab content
    document.querySelectorAll('.tab-content').forEach(content => {
        content.classList.remove('active');
    });
    document.getElementById(`${tabName}Tab`).classList.add('active');
}

// Admin functions
let createSessionModal = null;

function showCreateSessionModal() {
    if (!createSessionModal) {
        createSessionModal = document.getElementById('createModal');
    }
    if (createSessionModal) {
        createSessionModal.style.display = 'flex';
    }
}

function hideCreateModal() {
    if (createSessionModal) {
        createSessionModal.style.display = 'none';
    }
}

function createSession(event) {
    event.preventDefault();
    
    const form = event.target;
    const formData = new FormData(form);
    const data = {};
    
    for (const [key, value] of formData.entries()) {
        if (value !== '') {
            data[key] = value;
        }
    }
    
    fetch('/admin/session/create', {
        method: 'POST',
        headers: {
            'Content-Type': 'application/json',
            'X-Requested-With': 'XMLHttpRequest'
        },
        body: JSON.stringify(data)
    })
    .then(response => response.json())
    .then(data => {
        if (data.success) {
            showNotification('Session created successfully!', 'success');
            hideCreateModal();
            form.reset();
            // Reload admin dashboard
            router.handleRoute('/admin', true);
        } else {
            showNotification(data.error || 'Failed to create session', 'error');
        }
    })
    .catch(error => {
        console.error('Error:', error);
        showNotification('Failed to create session', 'error');
    });
}

async function toggleSession(sessionId) {
    try {
        const response = await fetch(`/admin/session/${sessionId}/toggle`, {
            method: 'POST',
            headers: {
                'X-Requested-With': 'XMLHttpRequest'
            }
        });
        
        const data = await response.json();
        if (data.success) {
            showNotification(`Session ${data.is_active ? 'activated' : 'deactivated'}`, 'success');
            // Reload admin dashboard
            router.handleRoute('/admin', true);
        } else {
            showNotification('Failed to toggle session', 'error');
        }
    } catch (error) {
        console.error('Error:', error);
        showNotification('Failed to toggle session', 'error');
    }
}

async function deleteSession(sessionId) {
    if (!confirm('Are you sure you want to delete this session? All files will be deleted.')) {
        return;
    }
    
    try {
        const response = await fetch(`/admin/session/${sessionId}/delete`, {
            method: 'POST',
            headers: {
                'X-Requested-With': 'XMLHttpRequest'
            }
        });
        
        const data = await response.json();
        if (data.success) {
            showNotification('Session deleted successfully', 'success');
            // Reload admin dashboard
            router.handleRoute('/admin', true);
        } else {
            showNotification('Failed to delete session', 'error');
        }
    } catch (error) {
        console.error('Error:', error);
        showNotification('Failed to delete session', 'error');
    }
}

async function deleteUpload(uploadId) {
    if (!confirm('Are you sure you want to delete this file?')) {
        return;
    }
    
    try {
        const response = await fetch(`/admin/upload/${uploadId}/delete`, {
            method: 'POST',
            headers: {
                'X-Requested-With': 'XMLHttpRequest'
            }
        });
        
        const data = await response.json();
        if (data.success) {
            showNotification('File deleted successfully', 'success');
            // Reload current page
            router.handleRoute(window.location.pathname, true);
        } else {
            showNotification('Failed to delete file', 'error');
        }
    } catch (error) {
        console.error('Error:', error);
        showNotification('Failed to delete file', 'error');
    }
}

function showQR(code) {
    const qrUrl = `/${code}/qr`;
    const modal = document.createElement('div');
    modal.className = 'modal';
    modal.style.display = 'flex';
    modal.innerHTML = `
        <div class="modal-content" style="max-width: 400px;">
            <div class="modal-header">
                <h2><i class="fas fa-qrcode"></i> QR Code</h2>
                <button class="close-modal" onclick="this.closest('.modal').remove()">&times;</button>
            </div>
            <div style="text-align: center; padding: 20px;">
                <img src="${qrUrl}" alt="QR Code" style="max-width: 100%;">
                <p style="margin-top: 20px;">Scan to access upload page</p>
            </div>
        </div>
    `;
    document.body.appendChild(modal);
}

function copyURL(url) {
    copyToClipboard(url);
}

// Initialize login form handler when page loads
document.addEventListener('DOMContentLoaded', () => {
    const loginForm = document.querySelector('form[action*="login"]');
    if (loginForm) {
        loginForm.addEventListener('submit', handleLoginSubmit);
    }
    
    const createSessionForm = document.getElementById('createSessionForm');
    if (createSessionForm) {
        createSessionForm.addEventListener('submit', createSession);
    }
});
