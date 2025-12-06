// Statistics and Real-time Updates

// Update session stats in real-time
async function updateSessionStats(sessionCode) {
    try {
        const response = await fetch(`/api/session/${sessionCode}/info`);
        const data = await response.json();
        
        if (data.stats) {
            const fileCount = document.getElementById('fileCount');
            const sizeCount = document.getElementById('sizeCount');
            const downloadCount = document.getElementById('downloadCount');
            
            if (fileCount) {
                fileCount.textContent = `${data.stats.files_count}${data.stats.max_files ? '/' + data.stats.max_files : ''}`;
            }
            if (sizeCount) {
                sizeCount.textContent = `${data.stats.current_size_mb}${data.stats.max_size_mb ? '/' + data.stats.max_size_mb : ''}`;
            }
            if (downloadCount) {
                downloadCount.textContent = `${data.stats.download_count}${data.stats.max_downloads ? '/' + data.stats.max_downloads : ''}`;
            }
        }
    } catch (error) {
        console.error('Failed to update stats:', error);
    }
}

// Auto-refresh stats every 10 seconds on upload page
if (typeof sessionCode !== 'undefined') {
    setInterval(() => {
        updateSessionStats(sessionCode);
    }, 10000);
}

// Add animation to stats
document.addEventListener('DOMContentLoaded', () => {
    const stats = document.querySelectorAll('.stat');
    stats.forEach((stat, index) => {
        stat.style.animationDelay = `${index * 0.1}s`;
        stat.style.animation = 'fadeIn 0.5s ease forwards';
    });
});
