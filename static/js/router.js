// Simple SPA Router
class Router {
    constructor() {
        this.routes = {};
        this.currentRoute = null;
        this.init();
    }

    init() {
        // Handle browser back/forward buttons
        window.addEventListener('popstate', (e) => {
            this.handleRoute(window.location.pathname, false);
        });

        // Intercept all link clicks
        document.addEventListener('click', (e) => {
            const link = e.target.closest('a[href]');
            if (link && link.href.startsWith(window.location.origin)) {
                e.preventDefault();
                const path = link.getAttribute('href');
                this.navigate(path);
            }
        });

        // Handle initial route
        this.handleRoute(window.location.pathname, false);
    }

    register(path, handler) {
        this.routes[path] = handler;
    }

    navigate(path, pushState = true) {
        if (pushState) {
            window.history.pushState({}, '', path);
        }
        this.handleRoute(path, true);
    }

    async handleRoute(path, isNavigation) {
        // Check if it's a dynamic route
        let handler = this.routes[path];
        let params = {};

        // If no exact match, check for dynamic routes
        if (!handler) {
            for (const [route, routeHandler] of Object.entries(this.routes)) {
                const pattern = route.replace(/:\w+/g, '([^/]+)');
                const regex = new RegExp(`^${pattern}$`);
                const match = path.match(regex);
                
                if (match) {
                    handler = routeHandler;
                    // Extract parameter names and values
                    const paramNames = route.match(/:\w+/g) || [];
                    paramNames.forEach((name, index) => {
                        params[name.substring(1)] = match[index + 1];
                    });
                    break;
                }
            }
        }

        if (handler) {
            this.currentRoute = path;
            await handler(params, isNavigation);
        } else {
            // 404 - route not found
            console.warn('Route not found:', path);
        }
    }
}

// Initialize router
const router = new Router();

// Helper function to load page content via AJAX
async function loadPage(url, method = 'GET', data = null) {
    try {
        const options = {
            method: method,
            headers: {
                'X-Requested-With': 'XMLHttpRequest',
                'Content-Type': 'application/json'
            }
        };

        if (data && method !== 'GET') {
            options.body = JSON.stringify(data);
        }

        const response = await fetch(url, options);
        
        if (response.redirected) {
            router.navigate(new URL(response.url).pathname);
            return null;
        }

        const contentType = response.headers.get('content-type');
        
        if (contentType && contentType.includes('application/json')) {
            return await response.json();
        } else {
            return await response.text();
        }
    } catch (error) {
        console.error('Error loading page:', error);
        showNotification('Failed to load page', 'error');
        return null;
    }
}

// Helper function to update page content
function updateContent(html) {
    const container = document.querySelector('.container');
    if (container) {
        // Keep flash messages
        const flashMessages = container.querySelector('.flash-messages');
        container.innerHTML = html;
        if (flashMessages && flashMessages.children.length > 0) {
            const newFlashContainer = container.querySelector('.flash-messages');
            if (newFlashContainer) {
                // Merge flash messages
                while (flashMessages.firstChild) {
                    newFlashContainer.appendChild(flashMessages.firstChild);
                }
            } else {
                container.insertBefore(flashMessages, container.firstChild);
            }
        }
    }
}

// Register routes
router.register('/', async (params, isNavigation) => {
    if (!isNavigation) {
        return; // Let the server handle initial load
    }
    
    const response = await fetch('/', {
        headers: { 'X-Requested-With': 'XMLHttpRequest' }
    });
    
    if (response.redirected) {
        router.navigate(new URL(response.url).pathname);
        return;
    }
    
    const html = await response.text();
    updateContent(html);
});

router.register('/login', async (params, isNavigation) => {
    if (!isNavigation) {
        return; // Let the server handle initial load
    }
    
    const response = await fetch('/login', {
        headers: { 'X-Requested-With': 'XMLHttpRequest' }
    });
    
    if (response.redirected) {
        router.navigate(new URL(response.url).pathname);
        return;
    }
    
    const html = await response.text();
    updateContent(html);
});

router.register('/admin', async (params, isNavigation) => {
    if (!isNavigation) {
        return; // Let the server handle initial load
    }
    
    const data = await loadPage('/admin');
    if (data && data.success) {
        renderAdminDashboard(data.sessions);
    }
});

router.register('/admin/files', async (params, isNavigation) => {
    if (!isNavigation) {
        return; // Let the server handle initial load
    }
    
    const data = await loadPage('/admin/files');
    if (data && data.success) {
        renderFilesPage(data);
    }
});

router.register('/:code', async (params, isNavigation) => {
    if (!isNavigation) {
        return; // Let the server handle initial load
    }
    
    const data = await loadPage(`/${params.code}`);
    if (data && data.success) {
        renderUploadPage(data);
    } else if (data && data.redirect) {
        router.navigate(data.redirect);
    }
});

// Render functions
function renderAdminDashboard(sessions) {
    let html = `
        <div class="admin-dashboard">
            <header>
                <h1><i class="fas fa-tachometer-alt"></i> Admin Dashboard</h1>
                <div class="header-actions">
                    <a href="/admin/files" class="btn btn-secondary">
                        <i class="fas fa-folder-open"></i> All Files
                    </a>
                    <button onclick="showCreateSessionModal()" class="btn btn-primary">
                        <i class="fas fa-plus"></i> New Session
                    </button>
                    <a href="/logout" class="btn btn-danger" onclick="handleLogout(event)">
                        <i class="fas fa-sign-out-alt"></i> Logout
                    </a>
                </div>
            </header>
            
            <div class="sessions-grid">
    `;
    
    sessions.forEach(session => {
        const expiresAt = session.expires_at ? new Date(session.expires_at).toLocaleString() : 'Never';
        const activeClass = session.is_active ? 'active' : 'inactive';
        
        html += `
            <div class="session-card ${activeClass}">
                <div class="session-header">
                    <div>
                        <h3>${session.custom_name || session.short_code}</h3>
                        <span class="session-code">${session.short_code}</span>
                    </div>
                    <span class="status-badge ${activeClass}">${session.is_active ? 'Active' : 'Inactive'}</span>
                </div>
                
                <div class="session-info">
                    <div class="info-item">
                        <i class="fas fa-file"></i>
                        <span>${session.files_count}${session.max_files ? `/${session.max_files}` : ''} files</span>
                    </div>
                    <div class="info-item">
                        <i class="fas fa-download"></i>
                        <span>${session.download_count}${session.max_downloads ? `/${session.max_downloads}` : ''} downloads</span>
                    </div>
                    <div class="info-item">
                        <i class="fas fa-clock"></i>
                        <span>${expiresAt}</span>
                    </div>
                    ${session.has_pin ? '<div class="info-item"><i class="fas fa-lock"></i><span>Protected</span></div>' : ''}
                    ${session.admin_only ? '<div class="info-item"><i class="fas fa-user-shield"></i><span>Admin Only</span></div>' : ''}
                </div>
                
                <div class="session-actions">
                    <a href="/${session.short_code}" class="btn btn-sm btn-primary">
                        <i class="fas fa-external-link-alt"></i> Open
                    </a>
                    <button onclick="toggleSession(${session.id})" class="btn btn-sm btn-secondary">
                        <i class="fas fa-power-off"></i> ${session.is_active ? 'Deactivate' : 'Activate'}
                    </button>
                    <button onclick="deleteSession(${session.id})" class="btn btn-sm btn-danger">
                        <i class="fas fa-trash"></i> Delete
                    </button>
                    <button onclick="showQR('${session.short_code}')" class="btn btn-sm btn-secondary">
                        <i class="fas fa-qrcode"></i> QR
                    </button>
                </div>
            </div>
        `;
    });
    
    html += `
            </div>
        </div>
    `;
    
    updateContent(html);
}

function renderFilesPage(data) {
    let html = `
        <div class="files-page">
            <header>
                <h1><i class="fas fa-folder-open"></i> All Files</h1>
                <div class="header-actions">
                    <a href="/admin" class="btn btn-secondary">
                        <i class="fas fa-arrow-left"></i> Back to Dashboard
                    </a>
                    <a href="/logout" class="btn btn-danger" onclick="handleLogout(event)">
                        <i class="fas fa-sign-out-alt"></i> Logout
                    </a>
                </div>
            </header>
            
            <div class="stats-summary">
                <div class="stat-card">
                    <i class="fas fa-file"></i>
                    <div>
                        <h3>${data.total_files}</h3>
                        <p>Total Files</p>
                    </div>
                </div>
                <div class="stat-card">
                    <i class="fas fa-hdd"></i>
                    <div>
                        <h3>${formatFileSize(data.total_size)}</h3>
                        <p>Total Size</p>
                    </div>
                </div>
            </div>
    `;
    
    for (const [sessionId, sessionData] of Object.entries(data.sessions_data)) {
        html += `
            <div class="session-files">
                <h2>${sessionData.session.custom_name || sessionData.session.short_code} 
                    <span class="session-code">${sessionData.session.short_code}</span>
                </h2>
                <p class="session-size">Total: ${formatFileSize(sessionData.total_size)}</p>
                
                <div class="files-list">
        `;
        
        sessionData.files.forEach(file => {
            const uploadedAt = new Date(file.uploaded_at).toLocaleString();
            
            html += `
                <div class="file-item">
                    <div class="file-icon">
                        <i class="fas fa-${file.type === 'file' ? 'file' : file.type === 'url' ? 'link' : 'text'}"></i>
                    </div>
                    <div class="file-info">
                        <strong>${file.filename || (file.type === 'url' ? 'Link' : 'Text')}</strong>
                        <span>${file.type === 'file' ? formatFileSize(file.size) : ''} - ${uploadedAt}</span>
                    </div>
                    <button onclick="deleteUpload(${file.id})" class="btn btn-sm btn-danger">
                        <i class="fas fa-trash"></i> Delete
                    </button>
                </div>
            `;
        });
        
        html += `
                </div>
            </div>
        `;
    }
    
    html += `
        </div>
    `;
    
    updateContent(html);
}

function renderUploadPage(data) {
    const session = data.session;
    
    let html = `
        <div class="upload-page">
            <header>
                <h1><i class="fas fa-cloud-upload-alt"></i> ${session.name || session.code}</h1>
                ${session.has_pin ? '<p class="warning"><i class="fas fa-lock"></i> This session requires a PIN</p>' : ''}
                ${!data.valid ? `<p class="error">${data.error}</p>` : ''}
            </header>
            
            ${data.valid ? `
            <div class="upload-form">
                <div class="upload-tabs">
                    <button class="tab-btn active" onclick="switchTab('file')">
                        <i class="fas fa-file"></i> File
                    </button>
                    <button class="tab-btn" onclick="switchTab('url')">
                        <i class="fas fa-link"></i> URL
                    </button>
                    <button class="tab-btn" onclick="switchTab('text')">
                        <i class="fas fa-text"></i> Text
                    </button>
                </div>
                
                <form id="uploadForm" onsubmit="handleUpload(event, '${session.code}')">
                    ${session.has_pin ? `
                    <div class="form-group">
                        <label>PIN Code</label>
                        <input type="password" name="pin" required>
                    </div>
                    ` : ''}
                    
                    <div id="fileTab" class="tab-content active">
                        <div class="form-group">
                            <label>Select File</label>
                            <input type="file" name="file" id="fileInput">
                        </div>
                        <div id="uploadProgress" class="progress-bar" style="display: none;">
                            <div class="progress-fill"></div>
                        </div>
                    </div>
                    
                    <div id="urlTab" class="tab-content">
                        <div class="form-group">
                            <label>URL</label>
                            <input type="url" name="url" id="urlInput" placeholder="https://example.com">
                        </div>
                    </div>
                    
                    <div id="textTab" class="tab-content">
                        <div class="form-group">
                            <label>Text</label>
                            <textarea name="text" id="textInput" rows="5" placeholder="Enter your text here..."></textarea>
                        </div>
                    </div>
                    
                    <button type="submit" class="btn btn-primary btn-block">
                        <i class="fas fa-upload"></i> Upload
                    </button>
                </form>
            </div>
            ` : ''}
            
            ${data.uploads && data.uploads.length > 0 ? `
            <div class="uploads-list">
                <h2>Uploaded Files</h2>
                <div class="files-grid">
                    ${data.uploads.map(upload => {
                        const uploadedAt = new Date(upload.uploaded_at).toLocaleString();
                        return `
                        <div class="file-card">
                            <div class="file-icon">
                                <i class="fas fa-${upload.type === 'file' ? 'file' : upload.type === 'url' ? 'link' : 'text'}"></i>
                            </div>
                            <div class="file-info">
                                <strong>${upload.filename || (upload.type === 'url' ? 'Link' : 'Text')}</strong>
                                <span>${upload.type === 'file' ? formatFileSize(upload.size) : ''}</span>
                                <span class="upload-time">${uploadedAt}</span>
                            </div>
                            <a href="/${session.code}/download/${upload.id}" class="btn btn-sm btn-primary">
                                <i class="fas fa-download"></i> Download
                            </a>
                        </div>
                        `;
                    }).join('')}
                </div>
            </div>
            ` : ''}
        </div>
    `;
    
    updateContent(html);
}
